//! Local performance probe used by scripts/perf-capture.sh.
#[cfg(target_os = "macos")]
fn main() -> std::io::Result<()> {
    use ng_proto::{
        CaptureConfig, ClientMsg, HelperMsg, InterfaceSelection, LoopbackMode, Shutdown,
        read_helper, write_client,
    };
    use std::{
        io::{self, Write},
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };
    let seconds = std::env::args()
        .nth(1)
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|s| (1..=3600).contains(s))
        .ok_or(io::ErrorKind::InvalidInput)?;
    let config = CaptureConfig {
        interfaces: InterfaceSelection::Only(vec!["lo0".into()]),
        loopback: LoopbackMode::Full,
        ..Default::default()
    };
    let version = format!(
        "{}+{}",
        env!("CARGO_PKG_VERSION"),
        option_env!("NG_BUILD_NUMBER").unwrap_or("0")
    );
    let mut stream = ng_procinfo::connect_dev_helper(&version, &config)?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "epoch_ms,ps_recv,ps_drop,ps_ifdrop,client_drops,records_dropped,cpu_ms,rss_bytes"
    )?;
    while Instant::now() < deadline {
        match read_helper(&mut stream)? {
            HelperMsg::Stats(s) => {
                let ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                writeln!(
                    out,
                    "{ms},{},{},{},{},{},{},{}",
                    s.ps_recv,
                    s.ps_drop,
                    s.ps_ifdrop,
                    s.client_drops,
                    s.records_dropped,
                    s.cpu_user_ms + s.cpu_sys_ms,
                    s.rss_bytes
                )?;
                out.flush()?;
            }
            HelperMsg::Error(e) => {
                return Err(io::Error::other(format!("helper error {}", e.code)));
            }
            HelperMsg::CaptureStopped { reason } => {
                return Err(io::Error::other(format!("capture stopped {reason}")));
            }
            _ => {}
        }
    }
    write_client(&mut stream, &ClientMsg::Shutdown(Shutdown { reason: 3 }))
}
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("helper_stats requires macOS");
    std::process::exit(64);
}
