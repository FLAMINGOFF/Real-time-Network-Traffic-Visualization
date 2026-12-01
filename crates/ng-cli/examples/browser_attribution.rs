//! Hosted integration probe for one independently identified native browser socket.
#![forbid(unsafe_code)]
#[cfg(all(target_os = "macos", feature = "direct-capture"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use ng_engine::ng_proto::{
        CaptureConfig, CaptureMode, Dir, InterfaceSelection, LoopbackMode, PKT_PROC_DELEGATED,
    };
    use ng_engine::{Engine, Packet, ng_capture::LiveCapture, ng_procinfo};
    use std::{
        io::{self, BufRead, Write},
        net::Ipv4Addr,
        sync::mpsc,
        time::{Duration, Instant},
    };
    let server: u16 = std::env::args()
        .nth(1)
        .ok_or("missing local server port")?
        .parse()?;
    if server < 1024 {
        return Err("invalid server port".into());
    }
    let mut capture = LiveCapture::open(&CaptureConfig {
        interfaces: InterfaceSelection::Only(vec!["lo0".into()]),
        loopback: LoopbackMode::Full,
        ..Default::default()
    })?;
    let started = capture.started();
    if started.mode != CaptureMode::Pktap {
        return Err("PKTAP unavailable".into());
    }
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        if let Some(Ok(line)) = io::stdin().lock().lines().next() {
            let values: Vec<_> = line
                .split_whitespace()
                .filter_map(|v| v.parse::<i32>().ok())
                .collect();
            if let [port, owner, browser] = values.as_slice()
                && let Ok(port) = u16::try_from(*port)
                && port > 1023
                && *owner > 1
                && *browser > 1
                && owner != browser
            {
                let _ = tx.send((port, *owner, *browser));
            }
        }
    });
    println!("capture-ready");
    io::stdout().flush()?;
    let timeout = Instant::now() + Duration::from_secs(55);
    let local = std::net::IpAddr::V4(Ipv4Addr::LOCALHOST);
    let mut packets: Vec<Packet> = Vec::new();
    let mut witness = None;
    loop {
        if Instant::now() >= timeout {
            return Err("timed out waiting for a matching PKTAP socket owner".into());
        }
        if let Some((ts_us, mut record)) = capture.next_packet()?
            && record.src == local
            && record.dst == local
            && record.proto == 6
            && record.dport == server
            && record.dir == Dir::Out
        {
            record.payload = None;
            let comm = capture.last_process().map_or_else(String::new, |p| {
                if record.flags & PKT_PROC_DELEGATED != 0 && p.epid > 0 {
                    p.ecomm.clone()
                } else {
                    p.comm.clone()
                }
            });
            if packets.len() >= 512 {
                return Err("controlled socket exceeded packet budget".into());
            }
            packets.push(Packet {
                ts_us,
                record,
                comm,
                new_interface: None,
            });
        }
        if witness.is_none() {
            witness = rx.try_recv().ok();
        }
        let Some((client, owner, browser)) = witness else {
            continue;
        };
        if !packets
            .iter()
            .any(|p| p.record.sport == client && (p.record.pid == owner || p.record.epid == owner))
        {
            continue;
        }
        let (mut sockets, mut procs) = ng_procinfo::snapshot()?;
        sockets.retain(|s| {
            s.proto == 6
                && s.pid == owner
                && s.local == (Ipv4Addr::LOCALHOST, client).into()
                && s.remote == Some((Ipv4Addr::LOCALHOST, server).into())
        });
        if sockets.is_empty() {
            return Err("libproc socket owner did not agree with lsof".into());
        }
        procs.retain(|p| p.pid == owner || p.pid == browser);
        if ![owner, browser]
            .iter()
            .all(|id| procs.iter().any(|p| p.pid == *id))
        {
            return Err("libproc could not resolve the live browser and network process".into());
        }
        let mut engine = Engine::new();
        engine.set_interfaces(capture.interfaces());
        engine.update_processes(procs);
        engine.update_sockets(sockets);
        packets.retain(|p| p.record.sport == client);
        let count = packets.len();
        let owner_pid = packets.iter().filter(|p| p.record.pid == owner).count();
        let owner_epid = packets.iter().filter(|p| p.record.epid == owner).count();
        let delegated = packets
            .iter()
            .filter(|p| p.record.flags & PKT_PROC_DELEGATED != 0)
            .count();
        for p in packets {
            engine.ingest(p);
        }
        let rows = engine.flow_rows();
        let row = rows
            .iter()
            .find(|r| r.local_port == client && r.remote_port == server)
            .ok_or("matching browser flow missing from engine")?;
        if ![owner, browser].contains(&row.pid)
            || row.bytes_up == 0
            || row.group_key != "bundle:com.google.Chrome"
        {
            return Err(
                "engine did not attribute the native browser flow to the installed Chrome bundle"
                    .into(),
            );
        }
        println!(
            "{}",
            serde_json::json!({
                "dlt":started.dlt,"clientPacketsExamined":count,"ownerPidMatches":owner_pid,
                "ownerEffectivePidMatches":owner_epid,"delegatedFlagPackets":delegated,
                "libprocMatchesLsof":true,"engineGroupKey":row.group_key,"engineConfidence":row.confidence,
                "enginePidIsNetworkOwner":row.pid==owner,"enginePidIsBrowser":row.pid==browser
            })
        );
        return Ok(());
    }
}
#[cfg(not(all(target_os = "macos", feature = "direct-capture")))]
fn main() {
    eprintln!("browser_attribution requires macOS with direct-capture");
    std::process::exit(64);
}
