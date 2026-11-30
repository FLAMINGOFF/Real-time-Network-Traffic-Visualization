use crate::{layout::NgFrameHeader, model::NgFrame, *};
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
    pub timezone: String,
}

struct Shared {
    config: Config,
    engine: Mutex<Engine>,
    frame: ArcSwapOption<NgFrame>,
    seq: AtomicU64,
    source_state: AtomicU8,
    failed: AtomicBool,
    home: (f32, f32),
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
        _ => "helper",
    }
}

fn home(config: &Config) -> (f32, f32) {
    if config.kind == NG_SOURCE_SYNTHETIC {
        return (37.7749, -122.4194);
    }
    let Ok(bytes) = std::fs::read(config.resources.join("timezones.json")) else {
        return (0.0, 0.0);
    };
    let Ok(map) = serde_json::from_slice::<Value>(&bytes) else {
        return (0.0, 0.0);
    };
    let city = &map[&config.timezone];
    (
        city["lat"].as_f64().unwrap_or_default() as f32,
        city["lon"].as_f64().unwrap_or_default() as f32,
    )
}

impl Shared {
    fn set_status(&self, state: u8, status: &str) {
        self.source_state.store(state, Ordering::Release);
        if let Ok(mut engine) = self.engine.lock() {
            engine.set_source(source_name(self.config.kind), status);
        }
    }

    fn publish(&self, engine: &Engine, time: u64) {
        let header = NgFrameHeader {
            magic: 0x3146474e,
            abi_version: NG_ABI_VERSION,
            seq: self.seq.fetch_add(1, Ordering::Relaxed) + 1,
            engine_time_us: time,
            home_lat: self.home.0,
            home_lon: self.home.1,
            home_radius_km: 1500.0,
            source_kind: self.config.kind as u8,
            source_state: self.source_state.load(Ordering::Acquire),
            flags: if self.config.kind >= NG_SOURCE_SYNTHETIC {
                64
            } else {
                0
            },
            ..Default::default()
        };
        self.frame
            .store(Some(Arc::new(NgFrame::build(engine.render_rows(), header))));
    }
}

impl NgEngine {
    pub(crate) fn create(config: Config, sink: Option<Sink>) -> Result<Self, i32> {
        let mut engine = if config.kind == NG_SOURCE_SYNTHETIC {
            Engine::demo()
        } else {
            Engine::new()
        };
        if config.kind < NG_SOURCE_SYNTHETIC && config.flags & NG_CFG_IN_MEMORY_STORE == 0 {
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
        Ok(Self {
            shared: Arc::new(Shared {
                home: home(&config),
                config,
                engine: Mutex::new(engine),
                frame: ArcSwapOption::empty(),
                seq: 0.into(),
                source_state: 7.into(),
                failed: false.into(),
                sink,
            }),
            job: Mutex::new(None),
            stopping: false.into(),
        })
    }

    pub(crate) fn start(&self) -> i32 {
        let mut job = self.job.lock().unwrap();
        if job.is_some() || self.stopping.load(Ordering::Acquire) {
            return NG_E_STATE;
        }
        if self.shared.failed.load(Ordering::Acquire) {
            return NG_E_PANIC;
        }
        #[cfg(not(target_os = "macos"))]
        if self.shared.config.kind < NG_SOURCE_SYNTHETIC {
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
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    core(&shared, &cancelled, rx, &events)
                }))
                .is_err()
                {
                    shared.failed.store(true, Ordering::Release);
                    let _ = events.try_send(
                        br#"{"type":"engine.state","data":{"state":"failed","reason":"panic"}}"#
                            .to_vec(),
                    );
                }
            });
        let Ok(worker) = worker else { return NG_E_IO };
        #[allow(unused_mut)]
        let mut threads = vec![worker, event_thread];
        #[cfg(target_os = "macos")]
        if self.shared.config.kind < NG_SOURCE_SYNTHETIC {
            let shared = self.shared.clone();
            let cancelled = stop.clone();
            let sender = tx.clone();
            match thread::Builder::new()
                .name("engine-helper".into())
                .spawn(move || helper_loop(&shared, &cancelled, &sender))
            {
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
                return Ok(self
                    .shared
                    .engine
                    .lock()
                    .map_err(|_| NG_E_PANIC)?
                    .query(&request));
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

struct Replay {
    source: ng_engine::ReplaySource,
    pending: Option<ng_engine::Packet>,
    origin: Option<(u64, Instant)>,
    realtime: bool,
}

impl Replay {
    fn open(shared: &Shared) -> Result<Self, String> {
        let source = ng_engine::ReplaySource::open(std::path::Path::new(&shared.config.arg))?;
        source.configure(&mut shared.engine.lock().unwrap());
        Ok(Self {
            source,
            pending: None,
            origin: None,
            realtime: shared.config.flags & NG_CFG_REPLAY_REALTIME != 0,
        })
    }

    /// Read at most one small batch before checking shutdown and queued UI requests.
    fn pump(&mut self, engine: &mut Engine) -> Result<Option<Duration>, String> {
        for _ in 0..256 {
            let packet = match self.pending.take() {
                Some(packet) => packet,
                None => match self.source.next_event()? {
                    ng_engine::ReplayEvent::Packet(p) => p,
                    ng_engine::ReplayEvent::Skipped => continue,
                    ng_engine::ReplayEvent::End => return Ok(None),
                },
            };
            if self.realtime {
                let (first, started) = *self
                    .origin
                    .get_or_insert_with(|| (packet.ts_us, Instant::now()));
                let wait = Duration::from_micros(packet.ts_us.saturating_sub(first))
                    .saturating_sub(started.elapsed());
                if !wait.is_zero() {
                    self.pending = Some(packet);
                    return Ok(Some(wait));
                }
            }
            let ts = packet.ts_us;
            engine.ingest(packet);
            engine.advance(ts);
        }
        Ok(Some(Duration::ZERO))
    }
}

fn core(shared: &Shared, stop: &AtomicBool, rx: Receiver<Work>, events: &SyncSender<Vec<u8>>) {
    let cfg = &shared.config;
    let mut event_seq = 0u64;
    let mut emit = |kind: &str, data: Value| {
        event_seq += 1;
        let data = json!({"type":kind,"seq":event_seq,"data":data});
        let _ = events.try_send(data.to_string().into_bytes());
    };
    {
        let mut engine = shared.engine.lock().unwrap();
        let fallback = cfg.resources.join("GeoFallback/dbip-country-lite.mmdb");
        let _ = engine.load_geo(&cfg.data.join("geo"), Some(&fallback));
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
    let mut last_state = u8::MAX;
    let mut deadline = Instant::now();
    while !stop.load(Ordering::Acquire) {
        let mut replay_wait = Duration::MAX;
        if let Some(ref mut source) = replay {
            let step = source.pump(&mut shared.engine.lock().unwrap());
            match step {
                Ok(Some(wait)) => replay_wait = wait,
                Ok(None) => {
                    replay = None;
                    shared.set_status(6, "finished");
                    deadline = Instant::now();
                }
                Err(_) => {
                    replay = None;
                    shared.set_status(3, "disconnected");
                    deadline = Instant::now();
                }
            }
        }
        if Instant::now() >= deadline {
            let time = now_us();
            let state = shared.source_state.load(Ordering::Acquire);
            if state != last_state {
                emit(
                    "engine.state",
                    json!({"sourceKind":cfg.kind,"sourceState":state}),
                );
                last_state = state;
            }
            let mut engine = shared.engine.lock().unwrap();
            if cfg.kind == NG_SOURCE_SYNTHETIC {
                engine.demo_tick_profile(time, &cfg.arg);
            } else if cfg.kind != NG_SOURCE_PCAP_FILE {
                engine.advance(time);
            }
            shared.publish(&engine, engine.now_us());
            deadline = Instant::now() + Duration::from_millis(100);
        }
        match rx.recv_timeout(replay_wait.min(deadline.saturating_duration_since(Instant::now()))) {
            Ok(Work::Query(request, send)) => {
                let _ = send.send(shared.engine.lock().unwrap().query(&request));
            }
            Ok(Work::Command(cmd)) => {
                let result = shared.engine.lock().unwrap().command(&cmd);
                if let Ok(mut envelope) = serde_json::from_str::<Value>(&result) {
                    if let Ok(request) = serde_json::from_str::<Value>(&cmd)
                        && let Some(id) = request.get("requestId")
                    {
                        envelope["requestId"] = id.clone();
                    }
                    emit("command.result", envelope);
                }
            }
            #[cfg(target_os = "macos")]
            Ok(Work::Helper(message)) => shared.engine.lock().unwrap().ingest_helper(*message),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(target_os = "macos")]
fn helper_loop(shared: &Shared, stop: &AtomicBool, tx: &SyncSender<Work>) {
    use ng_proto::{ClientMsg, HelperMsg};
    let mut delay = Duration::from_millis(250);
    while !stop.load(Ordering::Acquire) {
        shared.set_status(0, "connecting");
        let connect = if shared.config.kind == NG_SOURCE_DEV_HELPER {
            ng_procinfo::connect_dev_helper
        } else {
            ng_procinfo::connect_helper
        };
        let connection = connect(&shared.config.version, &ng_proto::CaptureConfig::default());
        match connection {
            Ok(mut stream) => {
                shared.set_status(1, "running");
                delay = Duration::from_millis(250);
                let mut ping = Instant::now();
                // Bound idle reads. A timeout restarts the handshake so that a partial message
                // can never be interpreted as the start of a new frame.
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                while !stop.load(Ordering::Acquire) {
                    if ping.elapsed() >= Duration::from_secs(1) {
                        if ng_proto::write_client(&mut stream, &ClientMsg::Ping { nonce: now_us() })
                            .is_err()
                        {
                            break;
                        }
                        ping = Instant::now();
                    }
                    match ng_proto::read_helper(&mut stream) {
                        Ok(HelperMsg::Error(_)) | Err(_) => break,
                        Ok(message) => {
                            if tx.send(Work::Helper(Box::new(message))).is_err() {
                                break;
                            }
                        }
                    }
                }
                let _ = ng_proto::write_client(&mut stream, &ClientMsg::StopCapture);
                shared.set_status(3, "disconnected");
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                shared.set_status(5, "unauthorized")
            }
            Err(_) => shared.set_status(3, "disconnected"),
        }
        let deadline = Instant::now() + delay;
        while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(50));
        }
        delay = (delay * 2).min(Duration::from_secs(30));
    }
}
