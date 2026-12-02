//! Opt-in FR-03 observations. This entire module and its packet counter are test-only.
use super::tests::{Session, create_engine};
use ng_engine::FlowRow;
use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const MINUTE_US: u64 = 60_000_000;
const MINUTES: usize = 10;

#[derive(Default, Clone, Copy)]
struct Counts {
    tcp: u64,
    attributed: u64,
    tunnel: u64,
    utun: u64,
    browser: u64,
    app_store: u64,
    terminal_curl: u64,
    vpn_globe_frames: u64,
    peak_vpn_arcs: usize,
}

impl Counts {
    fn json(&self) -> Value {
        json!({"tcpIpBytes": self.tcp, "attributedTcpIpBytes": self.attributed,
            "tunnelTcpIpBytes":self.tunnel, "utunTcpIpBytes":self.utun,
            "browserTcpIpBytes":self.browser,"appStoreTcpIpBytes":self.app_store,
            "terminalCurlTcpIpBytes":self.terminal_curl,
            "publishedFramesWithGeolocatedVpnArcs":self.vpn_globe_frames,
            "maxGeolocatedVpnArcsInFrame":self.peak_vpn_arcs})
    }
    fn add(&mut self, other: &Self) {
        self.tcp += other.tcp;
        self.attributed += other.attributed;
        self.tunnel += other.tunnel;
        self.utun += other.utun;
        self.browser += other.browser;
        self.app_store += other.app_store;
        self.terminal_curl += other.terminal_curl;
        self.vpn_globe_frames += other.vpn_globe_frames;
        self.peak_vpn_arcs = self.peak_vpn_arcs.max(other.peak_vpn_arcs);
    }
}

#[derive(Default)]
pub(in crate::runtime) struct Meter {
    start: Option<(Instant, u64)>,
    latest_ts: u64,
    minutes: [Counts; MINUTES],
}

impl Meter {
    fn slot(&mut self, ts: u64) -> Option<&mut Counts> {
        let (_, first) = self.start?;
        self.minutes
            .get_mut((ts.checked_sub(first)? / MINUTE_US) as usize)
    }

    pub(super) fn packet(&mut self, ts: u64, tcp_bytes: u32, iface: &str, row: &FlowRow) {
        self.start.get_or_insert_with(|| (Instant::now(), ts));
        self.latest_ts = self.latest_ts.max(ts);
        let Some(c) = self.slot(ts) else { return };
        let bytes = u64::from(tcp_bytes);
        if bytes == 0 {
            return;
        }
        c.tcp += bytes;
        if ng_capture::interface_kind(iface) == ng_proto::IfaceKind::Tunnel {
            c.tunnel += bytes;
        }
        if iface.starts_with("utun") {
            c.utun += bytes;
        }
        if row.pid <= 0 || row.group_key == "synthetic:unknown" {
            return;
        }
        c.attributed += bytes;
        // Workload-specific classes; the remaining identified traffic still counts above.
        let name = row.app.as_str();
        if [
            "Safari",
            "Google Chrome",
            "Firefox",
            "firefox",
            "Microsoft Edge",
            "Brave Browser",
        ]
        .contains(&name)
            || [
                "com.apple.Safari",
                "com.google.Chrome",
                "org.mozilla.firefox",
                "com.microsoft.edgemac",
                "com.brave.Browser",
            ]
            .iter()
            .any(|id| {
                row.group_key.strip_prefix("bundle:").is_some_and(|bundle| {
                    bundle == *id || bundle.strip_prefix(id).is_some_and(|s| s.starts_with('.'))
                })
            })
        {
            c.browser += bytes;
        } else if ["App Store", "appstored", "storeassetd", "storedownloadd"].contains(&name) {
            c.app_store += bytes;
        } else if name == "curl" {
            c.terminal_curl += bytes;
        }
    }
    fn frame(&mut self, ts: u64, arcs: usize) {
        if let Some(c) = self.slot(ts)
            && arcs > 0
        {
            c.vpn_globe_frames += 1;
            c.peak_vpn_arcs = c.peak_vpn_arcs.max(arcs);
        }
    }
}

#[test]
#[ignore = "requires administrator-approved live traffic and an interactive ten-minute workload"]
fn measure_ten_minutes_of_terminal_tcp_attribution() {
    let output = std::env::var_os("NETGLOBE_FR03_REPORT")
        .expect("set NETGLOBE_FR03_REPORT to a new JSON file");
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .unwrap();
    let resources = std::path::PathBuf::from(
        std::env::var_os("NETGLOBE_FR03_RESOURCES")
            .expect("set NETGLOBE_FR03_RESOURCES to the app's Contents/Resources"),
    );
    assert!(
        resources
            .join("GeoFallback/dbip-country-lite.mmdb")
            .is_file(),
        "missing the app's country database"
    );
    let session = Session::new();
    let engine = create_engine(&session, resources);
    assert!(
        engine
            .shared
            .terminal_measurement
            .set(Mutex::new(Meter::default()))
            .is_ok()
    );
    assert_eq!(engine.start(), crate::NG_OK);
    let fifo = session
        .0
        .join("packets")
        .to_string_lossy()
        .replace('\'', "'\"'\"'");
    eprintln!(
        "Run this in a second Terminal; press Control-C there after the report is written:\n/usr/bin/sudo /usr/sbin/tcpdump -n -p -U --immediate-mode -i pktap,all -s {} -w - | {{ /usr/bin/printf N; /bin/cat; }} > '{}'",
        crate::sys::ng_capture_default_snaplen(),
        fifo
    );
    let meter = engine.shared.terminal_measurement.get().unwrap();
    let waiting = Instant::now();
    let mut emitted = 0;
    let mut last_seq = 0;
    let mut window_complete = false;
    loop {
        let mut m = meter.lock().unwrap();
        if let Some(f) = engine.shared.frame.load_full()
            && f.header.seq != last_seq
        {
            last_seq = f.header.seq;
            m.frame(f.header.engine_time_us, f.vpn_globe_arcs());
        }
        if let Some((started, first)) = m.start {
            let elapsed = started.elapsed().as_secs();
            while emitted < MINUTES
                && elapsed >= (emitted as u64 + 1) * 60
                && m.latest_ts >= first + (emitted as u64 + 1) * MINUTE_US
            {
                eprintln!("minute {} {}", emitted + 1, m.minutes[emitted].json());
                emitted += 1;
            }
            window_complete = elapsed >= 600 && m.latest_ts >= first + MINUTES as u64 * MINUTE_US;
            if window_complete || elapsed >= 630 {
                break;
            }
        } else if waiting.elapsed() >= Duration::from_secs(300) {
            break;
        }
        if matches!(engine.shared.source_state.load(Ordering::Acquire), 3 | 7) {
            break;
        }
        drop(m);
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(engine.stop(), crate::NG_OK);
    let m = meter.lock().unwrap();
    let mut total = Counts::default();
    let minutes = m
        .minutes
        .iter()
        .enumerate()
        .map(|(i, c)| {
            total.add(c);
            json!({"minute":i+1,"counts":c.json()})
        })
        .collect::<Vec<_>>();
    let known_pct = (total.tcp > 0).then(|| 100.0 * total.attributed as f64 / total.tcp as f64);
    let pass = window_complete
        && known_pct.is_some_and(|p| p >= 98.0)
        && total.browser > 0
        && total.app_store > 0
        && total.terminal_curl > 0
        && total.utun > 0
        && total.peak_vpn_arcs > 0;
    let report = json!({"requestedSeconds":600,"complete":window_complete,"passes":pass,
        "minutes":minutes,"totals":total.json(),"attributedTcpIpBytePercent":known_pct});
    writeln!(out, "{}", serde_json::to_string_pretty(&report).unwrap()).unwrap();
    eprintln!("ten-minute total {} coverage={known_pct:?}", total.json());
    assert!(
        pass,
        "see the aggregate report for missing workload or coverage"
    );
}
