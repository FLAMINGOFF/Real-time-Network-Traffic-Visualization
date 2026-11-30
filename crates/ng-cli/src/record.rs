use ng_engine::{PcapWriter, ng_capture::LiveCapture, ng_procinfo, ng_proto::CaptureConfig};
use serde_json::json;
use std::{io, os::unix::fs::OpenOptionsExt, path::Path, time::Instant};

pub fn run(args: &[String]) -> Result<(), String> {
    let mut secs = None;
    let mut destination = None;
    let mut it = args.iter();
    while let Some(k) = it.next() {
        match k.as_str() {
            "--seconds" => {
                secs = Some(
                    it.next()
                        .ok_or("missing duration")?
                        .parse::<u64>()
                        .map_err(|_| "invalid duration")?,
                )
            }
            "--out" => destination = Some(it.next().ok_or("missing output path")?),
            _ => return Err("dev record accepts --seconds and --out".into()),
        }
    }
    let secs = secs
        .filter(|n| (1..=86400).contains(n))
        .ok_or("duration must be between 1 and 86400 seconds")?;
    let path = Path::new(destination.ok_or("missing --out")?).with_extension("pcap");
    let side = path.with_extension("procs.json");
    let mut capture = LiveCapture::open(&CaptureConfig::default()).map_err(|e| e.to_string())?;
    let open = |path: &Path| {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
    };
    let file = open(&path).map_err(|e| e.to_string())?;
    let sidecar = match open(&side) {
        Ok(f) => f,
        Err(e) => {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(e.to_string());
        }
    };
    let result = (|| -> io::Result<()> {
        let mut output = PcapWriter::new(io::BufWriter::new(file), 258, 262144)?;
        let mut size = 24;
        let mut processes = std::collections::BTreeMap::new();
        let mut observed = std::collections::BTreeSet::new();
        let start = Instant::now();
        let mut next = 0;
        while start.elapsed().as_secs() < secs {
            if start.elapsed().as_secs() >= next {
                if let Ok((_, procs)) = ng_procinfo::snapshot() {
                    for p in procs {
                        processes.insert(p.pid, p);
                    }
                }
                next = start.elapsed().as_secs() + 2;
            }
            if let Some((dlt, frame)) = capture.next_raw_packet()? {
                if dlt != 258 {
                    return Err(io::Error::other("inconsistent recording link type"));
                }
                size += 16 + frame.data.len();
                if size > 5 * 1024 * 1024 {
                    break;
                }
                if let Some((pid, epid)) = ng_engine::packet_process_ids(&frame.data) {
                    observed.insert(pid);
                    observed.insert(epid);
                }
                output.write_packet(&frame)?;
            }
        }
        output.flush()?;
        let local = capture
            .interfaces()
            .iter()
            .flat_map(|i| i.addrs.iter().map(|v| v.addr()))
            .collect::<Vec<_>>();
        let mut selected = observed.clone();
        for pid in observed {
            if let Some(p) = processes.get(&pid) {
                selected.insert(p.ppid);
                if let Some(r) = p.responsible_pid {
                    selected.insert(r);
                }
            }
        }
        let procs=selected.iter().filter_map(|pid|processes.get(pid)).map(|p|json!({"pid":p.pid,"ppid":p.ppid,"startUs":p.start_us,"comm":p.comm,"path":p.path,"responsiblePid":p.responsible_pid})).collect::<Vec<_>>();
        serde_json::to_writer_pretty(sidecar, &json!({"localAddresses":local,"processes":procs}))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&side);
    }
    result.map_err(|e| e.to_string())
}
