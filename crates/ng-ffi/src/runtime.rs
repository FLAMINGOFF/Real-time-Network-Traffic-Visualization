#[cfg(target_os = "macos")]
mod terminal;
use crate::location::Home;
use crate::{
    layout::NgFrameHeader,
    model::{FrameBuilder, NgFrame},
    *,
};
use arc_swap::ArcSwapOption;
use ng_engine::Engine;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) type Sink = Arc<dyn Fn(&[u8]) + Send + Sync>;
type Response = SyncSender<String>;
enum Work {
    Query(String, Response),
    Command(String),
    #[cfg(target_os = "macos")]
    Helper(Box<ng_proto::HelperMsg>),
    #[cfg(target_os = "macos")]
    HelperPanicked,
}

#[derive(Clone)]
pub(crate) struct Config {
    pub kind: u32,
    pub flags: u32,
    pub arg: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub version: String,
    pub data: PathBuf,
    pub resources: PathBuf,
    pub locale: String,
    pub timezone: String,
}

struct Shared {
    config: Config,
    #[cfg(all(test, target_os = "macos"))]
    terminal_measurement: std::sync::OnceLock<Mutex<terminal::measurement::Meter>>,
    #[cfg(target_os = "macos")]
    capture: Mutex<ng_proto::CaptureConfig>,
    engine: Mutex<Engine>,
    frame: ArcSwapOption<NgFrame>,
    frame_builder: Mutex<FrameBuilder>,
    seq: AtomicU64,
    source_state: AtomicU8,
    capture_gap_until: AtomicU64,
    failed: AtomicBool,
    home: Mutex<Home>,
    sink: Option<Sink>,
}

struct Job {
    stop: Arc<AtomicBool>,
    tx: SyncSender<Work>,
    threads: Vec<JoinHandle<()>>,
}

pub struct NgEngine {
    shared: Arc<Shared>,
    job: Mutex<Option<Job>>,
    stopping: AtomicBool,
}

fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}

fn source_name(kind: u32) -> &'static str {
    match kind {
        NG_SOURCE_SYNTHETIC => "synthetic",
        NG_SOURCE_PCAP_FILE => "pcap",
        NG_SOURCE_DEV_HELPER => "devHelper",
        NG_SOURCE_TERMINAL => "terminal",
        _ => "helper",
    }
}

impl Shared {
    fn query(&self, request: &str) -> String {
        let engine = self.engine.lock().unwrap();
        let input = serde_json::from_str::<Value>(request);
        if input.as_ref().is_ok_and(|v| v["op"] == "diag.stats") {
            let response = engine.query(request);
            if let Ok(mut value) = serde_json::from_str::<Value>(&response)
                && value["ok"] == true
            {
                value["result"]["framePoolMisses"] = self
                    .frame_builder
                    .lock()
                    .unwrap()
                    .frame_pool_misses()
                    .into();
                return value.to_string();
            }
            return response;
        }
        if let Ok(input) = input
            && let Some(op @ ("nodes.get" | "arcs.get" | "star.get")) = input["op"].as_str()
        {
            let key = match op {
                "nodes.get" => "nodeId",
                "arcs.get" => "arcId",
                _ => "entityId",
            };
            let Some(id) = input["args"][key].as_u64() else {
                return json!({"ok":false,"error":{"code":"invalid_arg","message":format!("expected {key}")}}).to_string();
            };
            return match self.frame.load().as_ref().and_then(|f| f.inspect(&engine, op, id)) {
                Some(value) => json!({"ok":true,"result":value}),
                None => json!({"ok":false,"error":{"code":"not_found","message":"item is no longer visible"}}),
            }.to_string();
        }
        engine.query(request)
    }
    fn set_status(&self, state: u8, status: &str) {
        self.source_state.store(state, Ordering::Release);
        if let Ok(mut engine) = self.engine.lock() {
            engine.set_source(source_name(self.config.kind), status);
        }
    }

    fn publish(&self, engine: &mut Engine) {
        let home = self.home.lock().unwrap();
        let time = engine.now_us();
        let header = NgFrameHeader {
            magic: 0x3146474e,
            abi_version: NG_ABI_VERSION,
            seq: self.seq.fetch_add(1, Ordering::Relaxed) + 1,
            engine_time_us: time,
            home_lat: home.lat,
            home_lon: home.lon,
            home_radius_km: home.radius,
            alert_new_count: engine.new_alert_count(),
            source_kind: self.config.kind as u8,
            source_state: self.source_state.load(Ordering::Acquire),
            flags: u32::from(engine.is_learning())
                | (u32::from(time < self.capture_gap_until.load(Ordering::Relaxed)) << 1)
                | (u32::from(
                    !engine.has_location_database() && self.config.kind != NG_SOURCE_SYNTHETIC,
                ) << 3)
                | (u32::from(!live_source(self.config.kind)) << 6)
                | (u32::from(engine.store_state().0) << 7),
            ..Default::default()
        };
        let frame = self.frame_builder.lock().unwrap().publish(engine, header);
        if live_source(self.config.kind) {
            engine.record_frame_publication(time);
        }
        self.frame.store(Some(frame));
    }
}

#[cfg(target_os = "macos")]
fn configure_capture(capture: &mut ng_proto::CaptureConfig, settings: &Value) {
    if let Some(ifaces) = settings.get("interfaces") {
        capture.interfaces = if let Some(names) = ifaces.as_array() {
            ng_proto::InterfaceSelection::Only(
                names
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            )
        } else {
            ng_proto::InterfaceSelection::All
        };
    }
    if let Some(enabled) = settings["loopbackCapture"].as_bool() {
        capture.loopback = if enabled {
            ng_proto::LoopbackMode::Control
        } else {
            ng_proto::LoopbackMode::Off
        };
    }
}

impl NgEngine {
    pub(crate) fn create(config: Config, sink: Option<Sink>) -> Result<Self, i32> {
        let _interval = ng_launch::Interval::engine_create();
        let mut engine = if config.kind == NG_SOURCE_SYNTHETIC {
            Engine::demo()
        } else {
            Engine::new()
        };
        engine.set_locale(&config.locale);
        if sink.is_some() {
            engine.enable_alert_events();
        }
        if live_source(config.kind) && config.flags & NG_CFG_IN_MEMORY_STORE == 0 {
            if !config.data.is_dir() {
                let mut builder = std::fs::DirBuilder::new();
                builder.recursive(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                builder.create(&config.data).map_err(|_| NG_E_IO)?;
            }
            engine.open_store(&config.data).map_err(|_| NG_E_STORE)?;
        }
        engine.set_source(source_name(config.kind), "stopped");
        let settings: Value =
            serde_json::from_str(&engine.query(r#"{"op":"settings.get"}"#)).unwrap_or_default();
        let home = Home::resolve(&config, &settings["result"]["homeCityId"]);
        home.apply(&mut engine);
        #[cfg(target_os = "macos")]
        let capture = {
            let mut capture = ng_proto::CaptureConfig::default();
            configure_capture(&mut capture, &settings["result"]);
            Mutex::new(capture)
        };
        let initial_state = if config.kind == NG_SOURCE_TERMINAL {
            0
        } else {
            7
        };
        Ok(Self {
            shared: Arc::new(Shared {
                #[cfg(all(test, target_os = "macos"))]
                terminal_measurement: Default::default(),
                home: Mutex::new(home),
                #[cfg(target_os = "macos")]
                capture,
                config,
                engine: Mutex::new(engine),
                frame: ArcSwapOption::empty(),
                frame_builder: Mutex::new(FrameBuilder::default()),
                seq: 0.into(),
                source_state: initial_state.into(),
                capture_gap_until: 0.into(),
                failed: false.into(),
                sink,
            }),
            job: Mutex::new(None),
            stopping: false.into(),
        })
    }

    pub(crate) fn start(&self) -> i32 {
        let _interval = ng_launch::Interval::engine_start();
        let mut job = self.job.lock().unwrap();
        if job.is_some() || self.stopping.load(Ordering::Acquire) {
            return NG_E_STATE;
        }
        if self.shared.failed.load(Ordering::Acquire) {
            return NG_E_PANIC;
        }
        #[cfg(not(target_os = "macos"))]
        if live_source(self.shared.config.kind) {
            return NG_E_UNSUPPORTED;
        }
        let (tx, rx) = mpsc::sync_channel(1024);
        let stop = Arc::new(AtomicBool::new(false));
        let (events, event_rx) = mpsc::sync_channel::<Vec<u8>>(4096);
        let sink = self.shared.sink.clone();
        let event_thread = thread::Builder::new()
            .name("engine-events".into())
            .spawn(move || {
                while let Ok(message) = event_rx.recv() {
                    if let Some(ref sink) = sink {
                        sink(&message);
                    }
                }
            });
        let Ok(event_thread) = event_thread else {
            return NG_E_IO;
        };
        let shared = self.shared.clone();
        let cancelled = stop.clone();
        let worker = thread::Builder::new()
            .name("engine-core".into())
            .spawn(move || {
                let mut sender = crate::events::Events::new(&events);
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    core(&shared, &cancelled, rx, &mut sender)
                }))
                .is_err()
                {
                    shared.failed.store(true, Ordering::Release);
                    cancelled.store(true, Ordering::Release);
                    sender.emit(
                        "engine.state",
                        json!({"state":"failed","reason":"panic","thread":"engine-core"}),
                    );
                }
            });
        let Ok(worker) = worker else { return NG_E_IO };
        #[allow(unused_mut)]
        let mut threads = vec![worker, event_thread];
        #[cfg(target_os = "macos")]
        if live_source(self.shared.config.kind) {
            let shared = self.shared.clone();
            let cancelled = stop.clone();
            let sender = tx.clone();
            match thread::Builder::new()
                .name("engine-capture".into())
                .spawn(move || {
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        if shared.config.kind == NG_SOURCE_TERMINAL {
                            terminal::run(&shared, &cancelled);
                        } else {
                            helper_loop(&shared, &cancelled, &sender);
                        }
                    }))
                    .is_err()
                    {
                        let _ = sender.send(Work::HelperPanicked);
                    }
                }) {
                Ok(thread) => threads.push(thread),
                Err(_) => {
                    stop.store(true, Ordering::Release);
                    drop(tx);
                    for t in threads {
                        let _ = t.join();
                    }
                    return NG_E_IO;
                }
            }
        }
        *job = Some(Job { stop, tx, threads });
        NG_OK
    }

    pub(crate) fn stop(&self) -> i32 {
        let mut slot = self.job.lock().unwrap();
        let Some(job) = slot.take() else { return NG_OK };
        self.stopping.store(true, Ordering::Release);
        drop(slot);
        job.stop.store(true, Ordering::Release);
        drop(job.tx);
        for thread in job.threads {
            let _ = thread.join();
        }
        self.shared.set_status(7, "stopped");
        self.stopping.store(false, Ordering::Release);
        NG_OK
    }

    pub(crate) fn query(&self, request: String) -> Result<String, i32> {
        if self.shared.failed.load(Ordering::Acquire) {
            return Err(NG_E_PANIC);
        }
        let (send, receive) = mpsc::sync_channel(1);
        {
            let slot = self.job.lock().unwrap();
            if let Some(job) = slot.as_ref() {
                job.tx
                    .try_send(Work::Query(request, send))
                    .map_err(|_| NG_E_BUSY)?;
            } else {
                return Ok(self.shared.query(&request));
            }
        }
        Ok(receive
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_else(|_| {
                r#"{"ok":false,"error":{"code":"timeout","message":"query timed out"}}"#.into()
            }))
    }

    pub(crate) fn command(&self, request: String) -> i32 {
        let Ok(envelope) = serde_json::from_str::<Value>(&request) else {
            return NG_E_INVALID_ARG;
        };
        if !matches!(
            envelope["op"].as_str(),
            Some(
                "ui.running_apps"
                    | "ui.user_idle"
                    | "ui.system_proxy"
                    | "view.set_window"
                    | "view.set_focus"
                    | "view.set_search"
                    | "view.set_selection"
                    | "apps.set_hidden"
                    | "apps.set_color"
                    | "alerts.ack"
                    | "alerts.mute"
                    | "trust.add"
                    | "trust.remove"
                    | "settings.set"
                    | "baseline.relearn"
                    | "geo.install_archive"
                    | "geo.import_mmdb"
                    | "helper.shutdown_uninstall"
                    | "trackers.import"
                    | "trackers.apply_update"
                    | "trackers.set_enabled"
                    | "trackers.remove"
                    | "data.clear_all"
            )
        ) {
            return NG_E_INVALID_ARG;
        }
        if self.shared.failed.load(Ordering::Acquire) {
            return NG_E_PANIC;
        }
        let slot = self.job.lock().unwrap();
        let Some(job) = slot.as_ref() else {
            return NG_E_STATE;
        };
        match job.tx.try_send(Work::Command(request)) {
            Ok(()) => NG_OK,
            Err(_) => NG_E_BUSY,
        }
    }

    pub(crate) fn frame(&self, after: u64) -> Option<Arc<NgFrame>> {
        if self.shared.failed.load(Ordering::Acquire) {
            return None;
        }
        self.shared
            .frame
            .load_full()
            .filter(|f| f.header.seq > after)
    }
}

impl Drop for NgEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

enum ReplayStep {
    Wait(Duration),
    Tick,
    End,
}

struct Replay {
    source: ng_engine::ReplaySource,
    pending: Option<ng_engine::Packet>,
    origin: Option<(u64, Instant)>,
    realtime: bool,
    next_tick: Option<u64>,
    last_packet: Option<u64>,
    eof: bool,
}

impl Replay {
    fn open(shared: &Shared) -> Result<Self, String> {
        let source = ng_engine::ReplaySource::open(std::path::Path::new(&shared.config.arg))?;
        source.configure(&mut shared.engine.lock().unwrap());
        Ok(Self {
            source,
            pending: None,
            origin: None,
            next_tick: None,
            last_packet: None,
            eof: false,
            realtime: shared.config.flags & NG_CFG_REPLAY_REALTIME != 0,
        })
    }

    /// Return to the command loop after one virtual tick or 256 records.
    fn pump(&mut self, engine: &mut Engine) -> Result<ReplayStep, String> {
        const TICK_US: u64 = 100_000;
        for _ in 0..256 {
            if self.pending.is_none() && !self.eof {
                match self.source.next_event()? {
                    ng_engine::ReplayEvent::Packet(p) => {
                        self.origin.get_or_insert_with(|| (p.ts_us, Instant::now()));
                        self.next_tick
                            .get_or_insert((p.ts_us / TICK_US + 1) * TICK_US);
                        self.pending = Some(p);
                    }
                    ng_engine::ReplayEvent::Skipped => continue,
                    ng_engine::ReplayEvent::End => self.eof = true,
                }
            }
            let Some(tick) = self.next_tick else {
                return Ok(ReplayStep::End);
            };
            // Complete the last partial second so its totals reach the display.
            let limit = match &self.pending {
                Some(packet) => packet.ts_us,
                None => {
                    let end = (self.last_packet.unwrap() / 1_000_000 + 1) * 1_000_000;
                    if tick > end {
                        return Ok(ReplayStep::End);
                    }
                    end
                }
            };
            let due = tick.min(limit);
            if self.realtime {
                let (first, started) = self.origin.unwrap();
                let wait = Duration::from_micros(due.saturating_sub(first))
                    .saturating_sub(started.elapsed());
                if !wait.is_zero() {
                    return Ok(ReplayStep::Wait(wait));
                }
            }
            if tick <= limit {
                self.next_tick = Some(tick + TICK_US);
                engine.advance(tick);
                return Ok(ReplayStep::Tick);
            }
            let packet = self.pending.take().expect("next event was a packet");
            self.last_packet = Some(
                self.last_packet
                    .map_or(packet.ts_us, |t| t.max(packet.ts_us)),
            );
            engine.ingest(packet);
        }
        Ok(ReplayStep::Wait(Duration::ZERO))
    }
}

fn core(
    shared: &Shared,
    stop: &AtomicBool,
    rx: Receiver<Work>,
    events: &mut crate::events::Events<'_>,
) {
    let startup = ng_launch::Interval::core_startup();
    let cfg = &shared.config;
    events.emit("engine.state", json!({"state":"running"}));
    {
        let mut engine = shared.engine.lock().unwrap();
        let fallback = cfg.resources.join("GeoFallback/dbip-country-lite.mmdb");
        let _ = engine.load_geo(&cfg.data.join("geo"), Some(&fallback));
        events.query_result(&engine, "geo.status");
    }
    let mut replay = None;
    if cfg.kind == NG_SOURCE_PCAP_FILE {
        shared.set_status(0, "connecting");
        match Replay::open(shared) {
            Ok(source) => {
                replay = Some(source);
                shared.set_status(1, "running");
            }
            Err(_) => shared.set_status(3, "disconnected"),
        }
    } else if cfg.kind == NG_SOURCE_SYNTHETIC {
        shared.set_status(1, "running");
    }
    drop(startup);
    let mut last_state = u8::MAX;
    let mut last_store = None;
    let mut learning = false;
    #[cfg(target_os = "macos")]
    let mut last_batch: Option<(u64, u64)> = None;
    #[cfg(target_os = "macos")]
    let mut last_drops = None;
    let mut deadline = Instant::now();
    let mut replay_frame_due = false;
    while !stop.load(Ordering::Acquire) {
        let mut replay_wait = Duration::MAX;
        if let Some(ref mut source) = replay {
            let step = source.pump(&mut shared.engine.lock().unwrap());
            match step {
                Ok(ReplayStep::Wait(wait)) => replay_wait = wait,
                Ok(ReplayStep::Tick) => {
                    replay_frame_due = true;
                    replay_wait = Duration::ZERO;
                }
                Ok(ReplayStep::End) => {
                    replay_frame_due = true;
                    replay = None;
                    shared.set_status(6, "finished");
                    deadline = Instant::now();
                }
                Err(_) => {
                    replay_frame_due = true;
                    replay = None;
                    shared.set_status(3, "disconnected");
                    deadline = Instant::now();
                }
            }
        }
        if replay_frame_due || Instant::now() >= deadline {
            let time = now_us();
            let state = shared.source_state.load(Ordering::Acquire);
            events.flush();
            if state != last_state {
                events.emit(
                    "source.status",
                    json!({"kind":source_name(cfg.kind),"status":match state {
                        0 => "connecting", 1 => "running", 2 => "stalled", 3 => "disconnected",
                        4 => "versionMismatch", 5 => "unauthorized", 6 => "finished", _ => "stopped",
                    }}),
                );
                last_state = state;
            }
            let mut engine = shared.engine.lock().unwrap();
            if cfg.kind == NG_SOURCE_SYNTHETIC {
                engine.demo_tick_profile(time, &cfg.arg);
            } else if cfg.kind != NG_SOURCE_PCAP_FILE {
                engine.advance(time);
            }
            for (kind, data) in engine.take_alert_events() {
                events.emit(kind, data);
            }
            if learning && !engine.is_learning() {
                events.emit("learning.finished", json!({}));
            }
            learning = engine.is_learning();
            let store = engine.store_state();
            if last_store != Some(store) {
                events.emit(
                    "store.status",
                    json!({"readOnly":store.0,
                    "error":if store.1 { Some("history_write_failed") } else { None }}),
                );
                last_store = Some(store);
            }
            if cfg.kind != NG_SOURCE_PCAP_FILE || replay_frame_due {
                shared.publish(&mut engine);
                replay_frame_due = false;
            }
            if shared.sink.is_some()
                && let Some(frame) = shared.frame.load().as_ref()
            {
                events.update_apps(frame);
            }
            deadline = Instant::now() + Duration::from_millis(100);
        }
        match rx.recv_timeout(replay_wait.min(deadline.saturating_duration_since(Instant::now()))) {
            Ok(Work::Query(request, send)) => {
                let _ = send.send(shared.query(&request));
            }
            Ok(Work::Command(cmd)) => {
                let request: Value = serde_json::from_str(&cmd).unwrap_or(Value::Null);
                let mut envelope = if request["op"] == "helper.shutdown_uninstall" {
                    shutdown_for_uninstall(cfg)
                } else {
                    let result = shared.engine.lock().unwrap().command(&cmd);
                    serde_json::from_str(&result).unwrap_or_else(|_| {
                        json!({"ok":false,"error":{"code":"internal","message":"invalid command result"}})
                    })
                };
                if cfg.kind == NG_SOURCE_PCAP_FILE && envelope["ok"] == true {
                    replay_frame_due = true;
                }
                if let Some(id) = request.get("requestId") {
                    envelope["requestId"] = id.clone();
                }
                if envelope["ok"] == true && request["op"] == "data.clear_all" {
                    let mut engine = shared.engine.lock().unwrap();
                    *shared.frame_builder.lock().unwrap() = FrameBuilder::default();
                    shared.publish(&mut engine);
                }
                #[cfg(target_os = "macos")]
                if envelope["ok"] == true {
                    if request["op"] == "settings.set" {
                        configure_capture(
                            &mut shared.capture.lock().unwrap(),
                            &request["args"]["patch"],
                        );
                    } else if request["op"] == "ui.system_proxy" {
                        let mut ports: Vec<u16> = ["http", "https", "socks"]
                            .iter()
                            .filter_map(|key| {
                                let item = &request["args"][*key];
                                let host = item["host"].as_str()?.trim_matches(['[', ']']);
                                let local = host.eq_ignore_ascii_case("localhost")
                                    || host
                                        .parse::<std::net::IpAddr>()
                                        .is_ok_and(|ip| ip.is_loopback());
                                if !local || item["enabled"] != true {
                                    return None;
                                }
                                u16::try_from(item["port"].as_u64()?)
                                    .ok()
                                    .filter(|p| *p != 0)
                            })
                            .collect();
                        ports.sort_unstable();
                        ports.dedup();
                        shared.capture.lock().unwrap().loopback_ports = ports;
                    }
                }
                if envelope["ok"] == true
                    && request["op"] == "settings.set"
                    && let Some(choice) = request["args"]["patch"].get("homeCityId")
                {
                    let home = Home::resolve(cfg, choice);
                    let mut engine = shared.engine.lock().unwrap();
                    home.apply(&mut engine);
                    *shared.home.lock().unwrap() = home;
                }
                if matches!(
                    request["op"].as_str(),
                    Some("geo.install_archive" | "geo.import_mmdb")
                ) {
                    events.emit("geo.installed",json!({"edition":request["args"]["edition"],"ok":envelope["ok"],"error":envelope.get("error")}));
                    if envelope["ok"] == true {
                        events.query_result(&shared.engine.lock().unwrap(), "geo.status");
                    }
                }
                if matches!(
                    request["op"].as_str(),
                    Some(
                        "trackers.import"
                            | "trackers.apply_update"
                            | "trackers.remove"
                            | "trackers.set_enabled"
                    )
                ) {
                    events.emit("trackers.updated",json!({"listId":envelope["result"].get("listId").unwrap_or(&request["args"]["listId"]),
                        "error":envelope.get("error")}));
                }
                events.emit("command.result", envelope);
            }
            #[cfg(target_os = "macos")]
            Ok(Work::HelperPanicked) => {
                shared.failed.store(true, Ordering::Release);
                stop.store(true, Ordering::Release);
                events.emit(
                    "engine.state",
                    json!({"state":"failed","reason":"panic","thread":"engine-capture"}),
                );
                return;
            }
            #[cfg(target_os = "macos")]
            Ok(Work::Helper(message)) => {
                match &*message {
                    ng_proto::HelperMsg::CaptureStarted(_) => {
                        last_batch = None;
                        last_drops = None;
                    }
                    ng_proto::HelperMsg::Stats(stats) => {
                        let drops = stats
                            .ps_drop
                            .saturating_add(stats.ps_ifdrop)
                            .saturating_add(stats.client_drops)
                            .saturating_add(stats.records_dropped);
                        let now = now_us();
                        if let Some((old, from)) = last_drops
                            && drops > old
                        {
                            shared
                                .capture_gap_until
                                .store(now.saturating_add(60_000_000), Ordering::Relaxed);
                            events.emit(
                                "capture.gap",
                                json!({"fromUs":from,"toUs":now,"dropped":drops-old}),
                            );
                        }
                        last_drops = Some((drops, now));
                    }
                    ng_proto::HelperMsg::PacketBatch(batch) => {
                        if let Some((seq, time)) = last_batch
                            && let Some(missing) = batch
                                .seq
                                .checked_sub(seq)
                                .and_then(|delta| delta.checked_sub(1))
                            && missing > 0
                        {
                            shared.capture_gap_until.store(
                                batch.base_ts_us.saturating_add(60_000_000),
                                Ordering::Relaxed,
                            );
                            events.emit("capture.gap",json!({"fromUs":time,"toUs":batch.base_ts_us,"missingBatches":missing}));
                        }
                        last_batch = Some((
                            batch.seq,
                            batch.base_ts_us.saturating_add(u64::from(
                                batch.records.last().map_or(0, |record| record.ts_off_us),
                            )),
                        ));
                    }
                    _ => {}
                }
                if let ng_proto::HelperMsg::Error(error) = &*message {
                    events.emit(
                        "helper.error",
                        json!({"code":error.code,"fatal":error.fatal}),
                    );
                }
                shared.engine.lock().unwrap().ingest_helper(*message);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    events.emit("engine.state", json!({"state":"stopped"}));
}

fn shutdown_for_uninstall(config: &Config) -> Value {
    #[cfg(target_os = "macos")]
    if config.kind == NG_SOURCE_HELPER {
        return match ng_procinfo::shutdown_helper(&config.version) {
            Ok(()) => json!({"ok":true,"result":{}}),
            Err(error) => {
                json!({"ok":false,"error":{"code":"helper_shutdown","message":error.to_string()}})
            }
        };
    }
    let _ = config;
    json!({"ok":false,"error":{"code":"unsupported","message":"requires the installed macOS capture source"}})
}

#[cfg(target_os = "macos")]
fn helper_loop(shared: &Shared, stop: &AtomicBool, tx: &SyncSender<Work>) {
    use ng_proto::{ClientMsg, HelperMsg};
    use std::hash::{BuildHasher, RandomState};
    let jitter = RandomState::new();
    let mut delay = Duration::from_millis(250);
    let mut failures = 0_u32;
    while !stop.load(Ordering::Acquire) {
        if failures < 3 {
            shared.set_status(0, "connecting");
        }
        let connect = if shared.config.kind == NG_SOURCE_DEV_HELPER {
            ng_procinfo::connect_dev_helper
        } else {
            ng_procinfo::connect_helper
        };
        let mut active = shared.capture.lock().unwrap().clone();
        let connection = connect(&shared.config.version, &active);
        match connection {
            Ok(mut stream) => {
                let mut reader = ng_proto::HelperReader::default();
                let mut ping = Instant::now();
                let mut last_received = Instant::now();
                let mut control = Instant::now();
                let mut stalled = false;
                let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                while !stop.load(Ordering::Acquire) {
                    if last_received.elapsed() >= Duration::from_secs(15) {
                        stalled = true;
                        break;
                    }
                    if control.elapsed() >= Duration::from_millis(250) {
                        let wanted = shared.capture.lock().unwrap().clone();
                        if wanted != active {
                            if ng_proto::write_client(
                                &mut stream,
                                &ClientMsg::StartCapture(wanted.clone()),
                            )
                            .is_err()
                            {
                                break;
                            }
                            active = wanted;
                        }
                        control = Instant::now();
                    }
                    if ping.elapsed() >= Duration::from_secs(5) {
                        if ng_proto::write_client(&mut stream, &ClientMsg::Ping { nonce: now_us() })
                            .is_err()
                        {
                            break;
                        }
                        ping = Instant::now();
                    }
                    match reader.read_next(&mut stream) {
                        Ok(None) => continue,
                        Ok(Some(HelperMsg::Error(error))) if error.fatal => {
                            let _ = tx.send(Work::Helper(Box::new(HelperMsg::Error(error))));
                            break;
                        }
                        Err(_) => break,
                        Ok(Some(message)) => {
                            last_received = Instant::now();
                            match &message {
                                HelperMsg::CaptureStarted(_) => {
                                    failures = 0;
                                    delay = Duration::from_millis(250);
                                    shared.set_status(1, "running");
                                }
                                HelperMsg::CaptureStopped { .. } => {
                                    shared.set_status(3, "disconnected")
                                }
                                _ => {}
                            }
                            if tx.send(Work::Helper(Box::new(message))).is_err() {
                                break;
                            }
                        }
                    }
                }
                let _ = ng_proto::write_client(&mut stream, &ClientMsg::StopCapture);
                if stalled {
                    shared.set_status(2, "stalled");
                } else {
                    shared.set_status(3, "disconnected");
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                shared.set_status(5, "unauthorized")
            }
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                shared.set_status(4, "versionMismatch")
            }
            Err(_) if failures >= 2 => shared.set_status(2, "stalled"),
            Err(_) => shared.set_status(3, "disconnected"),
        }
        failures = failures.saturating_add(1);
        let scale = 800 + jitter.hash_one((failures, now_us())) % 401;
        let deadline =
            Instant::now() + Duration::from_millis(delay.as_millis() as u64 * scale / 1000);
        while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(50));
        }
        delay = (delay * 2).min(Duration::from_secs(5));
    }
}

#[cfg(test)]
mod replay_clock_tests {
    use super::*;

    fn options(path: &std::path::Path, flags: u32) -> Config {
        Config {
            kind: NG_SOURCE_PCAP_FILE,
            flags,
            arg: path.to_string_lossy().into_owned(),
            version: "test".into(),
            data: PathBuf::new(),
            resources: PathBuf::new(),
            locale: "en".into(),
            timezone: "UTC".into(),
        }
    }

    #[test]
    fn accelerated_driver_publishes_each_virtual_tick_and_the_last_partial_second() {
        let mut capture =
            include_bytes!("../../../fixtures/pcap/synthetic-terminal-http.pcap").to_vec();
        let start = u32::from_le_bytes(capture[24..28].try_into().unwrap());
        let mut position = 24;
        while position < capture.len() {
            let len = u32::from_le_bytes(capture[position + 8..position + 12].try_into().unwrap())
                as usize;
            if position + 16 + len == capture.len() {
                capture[position..position + 4].copy_from_slice(&(start + 8).to_le_bytes());
            }
            position += 16 + len;
        }
        let path =
            std::env::temp_dir().join(format!("ng-replay-clock-{}.pcap", std::process::id()));
        std::fs::write(&path, capture).unwrap();
        let runtime = NgEngine::create(options(&path, 0), None).unwrap();
        let started = Instant::now();
        assert_eq!(runtime.start(), NG_OK);
        let final_frame = loop {
            if let Some(f) = runtime.frame(0)
                && f.header.source_state == 6
            {
                break f;
            }
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "MAX replay waited for virtual time"
            );
            thread::sleep(Duration::from_millis(5));
        };
        let end = (u64::from(start) + 9) * 1_000_000;
        assert_eq!(final_frame.header.engine_time_us, end);
        assert!(final_frame.header.seq >= 81);
        let response = runtime
            .query(r#"{"op":"activity.recent","args":{"seconds":10}}"#.to_owned())
            .unwrap();
        let value: Value = serde_json::from_str(&response).unwrap();
        let samples = value["result"].as_array().unwrap();
        let times: Vec<_> = samples
            .iter()
            .map(|v| v["tsUs"].as_u64().unwrap())
            .collect();
        assert_eq!(
            times,
            ((u64::from(start) + 1)..=(u64::from(start) + 9))
                .map(|s| s * 1_000_000)
                .collect::<Vec<_>>()
        );
        assert_eq!(runtime.stop(), NG_OK);
        let realtime = NgEngine::create(options(&path, NG_CFG_REPLAY_REALTIME), None).unwrap();
        assert_eq!(realtime.start(), NG_OK);
        let deadline = Instant::now() + Duration::from_secs(2);
        while realtime.frame(0).is_none() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        let stopped = Instant::now();
        assert_eq!(realtime.stop(), NG_OK);
        assert!(stopped.elapsed() < Duration::from_secs(2));
        std::fs::remove_file(path).unwrap();
    }
}
