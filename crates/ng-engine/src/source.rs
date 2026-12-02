use super::{Engine, Key, Packet};
use ng_identity::Process;
use ng_proto::{Dir, HelperMsg, PacketRecord, ProcInfoEntry, SocketEntry, TcpMeta};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::net::IpAddr;
use std::path::Path;

pub(crate) fn limited_file(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("expected a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("file exceeds allowed size".into());
    }
    Ok(bytes)
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Fixture {
    processes: Vec<Process>,
    local_addresses: Vec<IpAddr>,
    interfaces: Vec<ng_proto::InterfaceInfo>,
    sockets: Vec<SocketEntry>,
}

pub enum ReplayEvent {
    Packet(Packet),
    Skipped,
    End,
}
pub struct ReplaySource {
    reader: ng_decode::PcapReader<BufReader<File>>,
    decoder: ng_decode::Decoder,
    fixture: Fixture,
    names: BTreeMap<String, u16>,
}
impl ReplaySource {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        if !file.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("expected a pcap file".into());
        }
        let reader = ng_decode::PcapReader::new(BufReader::new(file)).map_err(|e| e.to_string())?;
        let side = path.with_extension("procs.json");
        let fixture = if side.exists() {
            let fixture: Fixture = serde_json::from_slice(&limited_file(&side, 8 * 1024 * 1024)?)
                .map_err(|e| e.to_string())?;
            if fixture.processes.len() > 20_000
                || fixture.local_addresses.len() > 4096
                || fixture.interfaces.len() > 512
                || fixture.sockets.len() > 200_000
            {
                return Err("oversized pcap sidecar".into());
            }
            fixture
        } else {
            Fixture::default()
        };
        Ok(Self {
            reader,
            decoder: ng_decode::Decoder::default(),
            names: fixture
                .interfaces
                .iter()
                .map(|i| (i.name.clone(), i.idx))
                .collect(),
            fixture,
        })
    }
    pub fn configure(&self, engine: &mut Engine) {
        engine.set_source("pcapFile", "running");
        engine.procs = self
            .fixture
            .processes
            .iter()
            .cloned()
            .map(|p| (p.pid, p))
            .collect();
        engine.set_interfaces(&self.fixture.interfaces);
        engine.locals.extend(
            self.fixture
                .local_addresses
                .iter()
                .copied()
                .map(ng_geo::normalized),
        );
        engine.update_sockets(self.fixture.sockets.clone());
    }
    pub fn next_event(&mut self) -> Result<ReplayEvent, String> {
        let Some(frame) = self.reader.next_packet().map_err(|e| e.to_string())? else {
            return Ok(ReplayEvent::End);
        };
        let Ok(d) = self
            .decoder
            .decode(self.reader.dlt, &frame.data, frame.ts_us)
        else {
            return Ok(ReplayEvent::Skipped);
        };
        let dir = match d.dir {
            ng_decode::Dir::Out => Dir::Out,
            ng_decode::Dir::In => Dir::In,
            ng_decode::Dir::Unknown => Dir::Unknown,
        };
        let comm = if d.flags & ng_proto::PKT_PROC_DELEGATED != 0 && d.epid > 0 {
            d.ecomm
        } else {
            d.comm
        };
        let (iface, new_interface) = if let Some(index) = self.names.get(d.iface) {
            (*index, None)
        } else if !d.iface.is_empty() && self.names.len() < 512 {
            let Some(index) = (1..=u16::MAX).find(|i| !self.names.values().any(|used| used == i))
            else {
                return Err("interface capacity exceeded".into());
            };
            let kind = if d.iface.starts_with("utun") || d.iface.starts_with("tun") {
                ng_proto::IfaceKind::Tunnel
            } else if d.iface.starts_with("bridge") {
                ng_proto::IfaceKind::Bridge
            } else if d.iface.starts_with("lo") {
                ng_proto::IfaceKind::Loopback
            } else if d.iface.starts_with("en") {
                ng_proto::IfaceKind::Ethernet
            } else {
                ng_proto::IfaceKind::Other
            };
            self.names.insert(d.iface.to_string(), index);
            (index, Some((kind, d.iface.to_owned())))
        } else {
            (0, None)
        };
        Ok(ReplayEvent::Packet(Packet {
            new_interface,
            ts_us: frame.ts_us,
            comm: comm.to_string(),
            record: PacketRecord {
                ts_off_us: 0,
                iface,
                dir,
                proto: d.proto,
                src: d.src,
                dst: d.dst,
                sport: d.sport,
                dport: d.dport,
                ip_len: d.ip_len,
                l4_len: d.l4_len,
                tcp: d.tcp.map(|v| TcpMeta {
                    seq: v.seq,
                    ack: v.ack,
                    flags: v.flags,
                    window: v.window,
                }),
                pid: d.pid,
                epid: d.epid,
                flags: d.flags,
                payload: (!d.payload.is_empty())
                    .then(|| d.payload[..d.payload.len().min(16384)].to_vec().into()),
            },
        }))
    }
}

impl Engine {
    pub fn replay_file(&mut self, path: &Path) -> Result<(), String> {
        let mut reader = ReplaySource::open(path)?;
        reader.configure(self);
        loop {
            match reader.next_event()? {
                ReplayEvent::Packet(p) => self.ingest(p),
                ReplayEvent::Skipped => continue,
                ReplayEvent::End => break,
            }
        }
        self.advance(self.now);
        self.settle_pending_nat(self.now, true);
        self.status = "finished".into();
        Ok(())
    }
    pub fn update_processes(&mut self, entries: Vec<ProcInfoEntry>) {
        for e in entries {
            if e.pid <= 0 || self.procs.len() >= 20_000 && !self.procs.contains_key(&e.pid) {
                continue;
            }
            let mut p = Process {
                pid: e.pid,
                ppid: e.ppid,
                start_us: e.start_us,
                comm: e.comm,
                path: e.path,
                responsible_pid: e.responsible_pid,
                cs_flags: e.cs_flags,
                ..Default::default()
            };
            if let Some(old) = self.procs.get(&e.pid)
                && old.path == p.path
                && old.start_us == p.start_us
            {
                p.bundle_id = old.bundle_id.clone();
                p.background = old.background;
                p.signing = old.signing;
                p.team_id = old.team_id.clone();
                p.monitor_process = old.monitor_process;
            } else if self.source != "pcapFile" {
                ng_identity::enrich_bundle(&mut p);
                #[cfg(target_os = "macos")]
                if let Some(path) = &p.path {
                    p.monitor_process = ng_identity::is_monitor_process(p.pid, path);
                }
            }
            if let Some(flag) = self.running.get(&p.pid) {
                p.background = *flag;
            }
            #[cfg(target_os = "macos")]
            if self.source != "pcapFile"
                && let Some(path) = &p.path
            {
                if self.signatures.is_none() {
                    self.signatures = ng_identity::SignatureCache::new();
                }
                if let Some((signing, team)) = self.signatures.as_mut().and_then(|s| s.lookup(path))
                {
                    p.signing = signing;
                    p.team_id = team;
                }
            }
            self.procs.insert(p.pid, p);
        }
        let keys = self
            .flows
            .iter()
            .filter(|(_, f)| {
                f.row.pid > 0
                    && self
                        .procs
                        .get(&f.row.pid)
                        .is_some_and(|p| p.start_us <= f.row.last_seen_us)
            })
            .map(|(&k, f)| (k, f.row.pid, f.row.confidence))
            .collect::<Vec<_>>();
        for (k, pid, conf) in keys {
            self.assign(k, pid, "", conf);
        }
    }
    /// The terminal stream has no helper batches; sample the packet clock directly.
    pub fn ingest_terminal(&mut self, packet: Packet) {
        self.ingest_terminal_observing(packet, |_| {});
    }

    /// Observe the same flow identity used to account for this packet.
    pub fn ingest_terminal_observing(
        &mut self,
        packet: Packet,
        attributed: impl FnOnce(&super::FlowRow),
    ) {
        self.latency.push(packet.ts_us);
        self.ingest_named(&packet, &packet.comm, attributed);
    }

    pub fn update_sockets(&mut self, entries: Vec<SocketEntry>) {
        self.sockets.clear();
        self.ports.clear();
        self.proxy_listeners.clear();
        for entry in entries.into_iter().take(200_000) {
            if let Some(remote) = entry.remote {
                let key = Key {
                    proto: entry.proto,
                    local: std::net::SocketAddr::new(
                        ng_geo::normalized(entry.local.ip()),
                        entry.local.port(),
                    ),
                    remote: std::net::SocketAddr::new(
                        ng_geo::normalized(remote.ip()),
                        remote.port(),
                    ),
                };
                self.sockets.insert(key, entry.pid);
            } else if entry.proto == 6
                && entry.pid > 0
                && (entry.local.ip().is_loopback() || entry.local.ip().is_unspecified())
            {
                self.proxy_listeners
                    .entry(entry.local.port())
                    .or_insert(entry.pid);
            } else if entry.proto == 17 {
                self.ports
                    .entry((entry.proto, entry.local.port()))
                    .or_default()
                    .push(entry);
            }
        }
        let upgrade = self
            .flows
            .iter()
            .filter_map(|(&key, f)| {
                if f.row.confidence >= 90
                    || self.now.saturating_sub(f.row.first_seen_us) > 30_000_000
                {
                    return None;
                }
                let (pid, conf) = self.socket_for(key)?;
                (conf > f.row.confidence).then_some((key, pid, conf))
            })
            .collect::<Vec<_>>();
        for (key, pid, conf) in upgrade {
            self.assign(key, pid, "", conf);
        }
    }
    pub fn ingest_helper(&mut self, msg: HelperMsg) {
        match msg {
            HelperMsg::PacketBatch(batch) => {
                let mut labels = BTreeMap::new();
                let mut earliest: Option<u64> = None;
                for label in batch.procs {
                    if !label.comm.is_empty() {
                        labels.insert(label.pid, label.comm);
                    }
                    if !label.ecomm.is_empty() {
                        labels.insert(label.epid, label.ecomm);
                    }
                }
                for record in batch.records {
                    if let Some(ts) = batch.base_ts_us.checked_add(u64::from(record.ts_off_us))
                        && ts > 0
                    {
                        earliest = Some(earliest.map_or(ts, |previous| previous.min(ts)));
                    }
                    let pid = if record.flags & ng_proto::PKT_PROC_DELEGATED != 0 && record.epid > 0
                    {
                        record.epid
                    } else {
                        record.pid
                    };
                    let packet = Packet {
                        new_interface: None,
                        ts_us: batch.base_ts_us.saturating_add(record.ts_off_us.into()),
                        comm: String::new(),
                        record,
                    };
                    self.ingest_named(&packet, labels.get(&pid).map_or("", String::as_str), |_| {});
                }
                if let Some(ts) = earliest
                    && matches!(self.source.as_str(), "helper" | "devHelper")
                {
                    self.latency.push(ts);
                }
            }
            HelperMsg::ProcessInfo(p) => self.update_processes(p.infos),
            HelperMsg::InterfacesChanged { interfaces } => self.set_interfaces(&interfaces),
            HelperMsg::SocketTable(t) if t.chunks <= 16 && t.chunks > 0 && t.chunk < t.chunks => {
                if self
                    .chunks
                    .as_ref()
                    .is_none_or(|s| s.0 != t.taken_at_us || s.1 != t.chunks)
                {
                    self.chunks = Some((t.taken_at_us, t.chunks, BTreeMap::new()));
                }
                let pending = self.chunks.as_mut().expect("initialized chunks");
                pending.2.insert(t.chunk, t.entries);
                if pending.2.len() == t.chunks as usize {
                    let entries = self
                        .chunks
                        .take()
                        .unwrap()
                        .2
                        .into_values()
                        .flatten()
                        .collect();
                    self.update_sockets(entries);
                }
            }
            HelperMsg::CaptureStarted(c) => {
                self.capture_info = serde_json::json!(c);
                self.status = "running".into();
            }
            HelperMsg::Stats(s) => self.helper_stats = serde_json::json!(s),
            HelperMsg::CaptureStopped { .. } => self.status = "disconnected".into(),
            _ => {}
        }
    }
}
