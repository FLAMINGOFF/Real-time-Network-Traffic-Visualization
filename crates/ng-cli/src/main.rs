#![forbid(unsafe_code)]
mod completions;
mod geo;
#[cfg(all(target_os = "macos", feature = "direct-capture"))]
mod record;

use ng_engine::Engine;
use serde_json::{Value, json};
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

const USAGE: &str = "netglobe replay <file.pcap> [--json]\nnetglobe watch --json [--demo] [--seconds N]\nnetglobe top [--demo] [--seconds N]\nnetglobe dev capture --seconds N --json (macOS)\nnetglobe dev record --seconds N --out <name> (macOS)\nnetglobe diag sockets [--json|--lsof] (macOS)\nnetglobe geo update (macOS)\nnetglobe completions <bash|fish|zsh>";

fn flow_line(row: &ng_engine::FlowRow) -> String {
    format!(
        "{:<18} {:<6} {:>10} {:>10}  {}:{}",
        row.app,
        row.proto,
        row.bytes_up,
        row.bytes_down,
        row.host
            .clone()
            .unwrap_or_else(|| row.remote_ip.to_string()),
        row.remote_port
    )
}

fn render(engine: &Engine, top: bool, output: &mut impl Write) -> io::Result<()> {
    let mut rows = engine.flow_rows();
    if top {
        rows.sort_by(|a, b| (b.up_bps + b.down_bps).total_cmp(&(a.up_bps + a.down_bps)));
        write!(output, "\x1b[H\x1b[2J")?;
        writeln!(
            output,
            "APPLICATION        PROTO     UP (B)   DOWN (B)  REMOTE"
        )?;
        for row in rows.iter().take(25) {
            writeln!(output, "{}", flow_line(row))?;
        }
    } else {
        let status: Value = serde_json::from_str(&engine.query(r#"{"op":"diag.stats"}"#))?;
        writeln!(
            output,
            "{}",
            json!({"type":"diag.stats","data":status["result"]})
        )?;
        for row in rows.iter().filter(|r| {
            r.last_seen_us
                >= status["result"]["nowUs"]
                    .as_u64()
                    .unwrap_or(0)
                    .saturating_sub(1_000_000)
        }) {
            writeln!(output, "{}", json!({"type":"flow","data":row}))?;
        }
    }
    output.flush()
}
#[derive(Default)]
struct Options {
    seconds: Option<u64>,
    demo: bool,
    json: bool,
}
fn options(args: &[String]) -> Result<Options, String> {
    let mut opt = Options::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--json" => opt.json = true,
            "--demo" => opt.demo = true,
            "--seconds" => {
                let n = iter
                    .next()
                    .ok_or("--seconds requires a duration")?
                    .parse::<u64>()
                    .map_err(|_| "invalid duration")?;
                if !(1..=86400).contains(&n) {
                    return Err("seconds must be between 1 and 86400".into());
                }
                opt.seconds = Some(n);
            }
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    Ok(opt)
}
fn demo(opt: Options, top: bool) -> Result<(), String> {
    let mut engine = Engine::demo();
    let start = Instant::now();
    let mut last = 0;
    let mut out = io::stdout().lock();
    loop {
        let elapsed = start.elapsed();
        engine.demo_tick(1_000_000 + elapsed.as_micros() as u64);
        if elapsed.as_secs() >= last {
            render(&engine, top, &mut out).map_err(|e| e.to_string())?;
            last = elapsed.as_secs() + 1;
        }
        if opt.seconds.is_some_and(|s| elapsed.as_secs() >= s) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(all(target_os = "macos", feature = "direct-capture"))]
fn capture(opt: Options, top: bool, raw: bool) -> Result<(), String> {
    use ng_engine::{Packet, ng_capture::LiveCapture, ng_procinfo, ng_proto::CaptureConfig};
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut capture =
        LiveCapture::open(&CaptureConfig::default()).map_err(|e| format!("open capture: {e}"))?;
    let mut e = Engine::new();
    e.set_source("directPcap", "running");
    let start = Instant::now();
    let mut next_snapshot = 0;
    let mut next_render = 0;
    let mut out = io::stdout().lock();
    if !top {
        writeln!(
            out,
            "{}",
            json!({"type":"capture.started","data":capture.started()})
        )
        .map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())?;
    }
    loop {
        let sec = start.elapsed().as_secs();
        if opt.seconds.is_some_and(|limit| sec >= limit) {
            break;
        }
        if sec >= next_snapshot {
            e.set_interfaces(capture.interfaces());
            if let Ok((sockets, processes)) = ng_procinfo::snapshot() {
                e.update_processes(processes);
                e.update_sockets(sockets);
            }
            next_snapshot = sec + 2;
        }
        if let Some((ts_us, record)) = capture.next_packet().map_err(|e| e.to_string())? {
            if raw {
                writeln!(out,"{}",json!({"tsUs":ts_us,"iface":record.iface,"dir":record.dir,"proto":record.proto,"src":record.src,"dst":record.dst,"sport":record.sport,"dport":record.dport,"ipLen":record.ip_len,"pid":record.pid,"epid":record.epid,"hasPayload":record.payload.is_some()})).map_err(|e|e.to_string())?;
            }
            let comm = capture.last_process().map_or_else(String::new, |p| {
                if record.flags & ng_engine::ng_proto::PKT_PROC_DELEGATED != 0 && p.epid > 0 {
                    p.ecomm.clone()
                } else {
                    p.comm.clone()
                }
            });
            e.ingest(Packet {
                new_interface: None,
                ts_us,
                record,
                comm,
            });
        }
        if sec >= next_render && !raw {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_micros() as u64;
            e.advance(now);
            render(&e, top, &mut out).map_err(|e| e.to_string())?;
            next_render = sec + 1;
        }
    }
    Ok(())
}
#[cfg(not(all(target_os = "macos", feature = "direct-capture")))]
fn capture(_: Options, _: bool, _: bool) -> Result<(), String> {
    Err(
        "Live capture requires the macOS direct-capture build. Use replay or watch --demo --json."
            .into(),
    )
}

fn run(args: &[String]) -> Result<(), String> {
    match args {
        [cmd, shell] if cmd == "completions" => {
            return completions::emit(shell.strip_prefix("--shell=").unwrap_or(shell));
        }
        [cmd, flag, shell] if cmd == "completions" && flag == "--shell" => {
            return completions::emit(shell);
        }
        [cmd, action] if cmd == "geo" && action == "update" => return geo::update(),
        [cmd] if matches!(cmd.as_str(), "-V" | "--version") => {
            println!("netglobe {}", env!("CARGO_PKG_VERSION"))
        }
        [] => println!("{USAGE}"),
        [cmd] if matches!(cmd.as_str(), "-h" | "--help" | "help") => println!("{USAGE}"),
        [cmd, args @ ..] if cmd == "replay" => {
            let (path, json) = match args {
                [path] if path != "--json" => (path, false),
                [path, flag] | [flag, path] if flag == "--json" && path != "--json" => (path, true),
                _ => return Err(USAGE.into()),
            };
            let mut engine = Engine::new();
            engine.replay_file(Path::new(path))?;
            for row in engine.flow_rows() {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string(&row).map_err(|e| e.to_string())?
                    );
                } else {
                    println!("{}", flow_line(&row));
                }
            }
        }
        [cmd, flags @ ..] if cmd == "watch" || cmd == "top" => {
            let opts = options(flags)?;
            if cmd == "watch" && !opts.json {
                return Err("watch requires --json".into());
            }
            if opts.demo {
                return demo(opts, cmd == "top");
            }
            return capture(opts, cmd == "top", false);
        }
        [dev, cmd, flags @ ..] if dev == "dev" && cmd == "capture" => {
            let opts = options(flags)?;
            if opts.seconds.is_none() || opts.demo || !opts.json {
                return Err("dev capture requires --seconds N --json".into());
            }
            return capture(opts, false, true);
        }
        #[cfg(all(target_os = "macos", feature = "direct-capture"))]
        [dev, cmd, flags @ ..] if dev == "dev" && cmd == "record" => return record::run(flags),
        #[cfg(all(target_os = "macos", feature = "direct-capture"))]
        [diag, cmd, flags @ ..] if diag == "diag" && cmd == "sockets" => {
            if flags == ["--lsof"] {
                let status = std::process::Command::new("/usr/sbin/lsof")
                    .args(["-nP", "-i", "-FpcPnT"])
                    .status()
                    .map_err(|e| e.to_string())?;
                if !status.success() {
                    return Err("lsof diagnostic failed".into());
                }
                return Ok(());
            }
            if !flags.is_empty() && flags != ["--json"] {
                return Err("diag sockets accepts --json".into());
            }
            let (sockets, _) = ng_engine::ng_procinfo::snapshot().map_err(|e| e.to_string())?;
            for s in sockets {
                println!("{}", json!(s));
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}
fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("netglobe: {message}");
            ExitCode::FAILURE
        }
    }
}
