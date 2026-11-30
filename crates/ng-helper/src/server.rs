use ng_capture::LiveCapture;
use ng_proto::*;
use std::{
    collections::BTreeMap,
    io::{self, Write},
    net::Shutdown as SocketShutdown,
    os::unix::net::UnixStream,
    sync::mpsc::{self, SyncSender},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const WRITE_QUEUE: usize = 8;
mod queue;
const CLIENTS: usize = 4;
type Snapshot = (Vec<SocketEntry>, Vec<ProcInfoEntry>);
trait Source: Sized {
    fn open(config: &CaptureConfig) -> io::Result<Self>;
    fn authorize(stream: &UnixStream, dev: bool) -> io::Result<()>;
    fn snapshot() -> io::Result<Snapshot>;
    fn interfaces(&self) -> &[InterfaceInfo];
    fn started(&self) -> CaptureStarted;
    fn stats(&self) -> HelperStats;
    fn last_process(&self) -> Option<&PktapProc> {
        None
    }
    fn next_packet(&mut self) -> io::Result<Option<(u64, PacketRecord)>>;
}
#[cfg(all(test, feature = "test-harness"))]
mod harness;
enum Event {
    Message(u64, ClientMsg),
    Closed(u64),
}
struct Client {
    tx: SyncSender<Vec<u8>>,
    stream: UnixStream,
    hello: bool,
    compatible: bool,
    closing: bool,
    config: Option<CaptureConfig>,
    seq: u64,
    drops: u64,
    records: u64,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}
fn version() -> String {
    format!(
        "{}+{}",
        env!("CARGO_PKG_VERSION"),
        option_env!("NG_BUILD_NUMBER").unwrap_or("0")
    )
}
fn error(code: u16, fatal: bool) -> HelperMsg {
    HelperMsg::Error(ErrorMsg {
        code,
        fatal,
        message: String::new(),
    })
}
impl Client {
    fn send(&self, msg: &HelperMsg) -> bool {
        let mut data = vec![];
        encode_helper(msg, &mut data).is_ok() && self.tx.try_send(data).is_ok()
    }
    fn disconnect(&mut self) {
        self.closing = true;
        let _ = self.stream.shutdown(SocketShutdown::Read);
    }
    fn batch(&mut self, base: u64, records: &[PacketRecord], procs: &[PktapProc]) {
        if self.send(&HelperMsg::PacketBatch(PacketBatch {
            seq: self.seq,
            base_ts_us: base,
            records: records.to_vec(),
            procs: procs.to_vec(),
        })) {
            self.records += records.len() as u64;
        } else {
            self.drops = self.drops.saturating_add(1);
        }
        self.seq = self.seq.wrapping_add(1);
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(SocketShutdown::Read);
    }
}
fn accept<S: Source>(
    mut stream: UnixStream,
    id: u64,
    dev: bool,
    events: SyncSender<Event>,
) -> io::Result<Client> {
    // BSD accept can inherit the listener's O_NONBLOCK. Framed I/O runs on
    // dedicated workers and must wait for a complete header and payload.
    stream.set_nonblocking(false)?;
    if let Err(err) = S::authorize(&stream, dev) {
        let _ = write_helper(&mut stream, &error(1, true));
        return Err(err);
    }
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut input = stream.try_clone()?;
    let mut output = stream.try_clone()?;
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(WRITE_QUEUE);
    thread::spawn(move || {
        for bytes in rx {
            if output.write_all(&bytes).is_err() {
                let _ = output.shutdown(SocketShutdown::Both);
                break;
            }
        }
        let _ = output.shutdown(SocketShutdown::Write);
    });
    thread::spawn(move || {
        while let Ok(msg) = read_client(&mut input) {
            let is_hello = matches!(msg, ClientMsg::Hello(_));
            if events.send(Event::Message(id, msg)).is_err() {
                return;
            }
            if is_hello {
                let _ = input.set_read_timeout(None);
            }
        }
        let _ = events.send(Event::Closed(id));
    });
    Ok(Client {
        tx,
        stream,
        hello: false,
        compatible: false,
        closing: false,
        config: None,
        seq: 0,
        drops: 0,
        records: 0,
    })
}
fn merge(clients: &BTreeMap<u64, Client>) -> Option<CaptureConfig> {
    let mut iter = clients.values().filter_map(|c| c.config.as_ref());
    let mut c = iter.next()?.clone();
    for other in iter {
        c.snaplen = c.snaplen.max(other.snaplen);
        c.payload_scale = c.payload_scale.max(other.payload_scale);
        c.socket_table_interval_ms = c
            .socket_table_interval_ms
            .min(other.socket_table_interval_ms);
        if (other.loopback as u8) > (c.loopback as u8) {
            c.loopback = other.loopback;
        }
        c.interfaces = match (&c.interfaces, &other.interfaces) {
            (InterfaceSelection::Only(a), InterfaceSelection::Only(b)) => {
                let mut all = a.clone();
                all.extend_from_slice(b);
                all.sort();
                all.dedup();
                InterfaceSelection::Only(all)
            }
            _ => InterfaceSelection::All,
        };
        c.loopback_ports.extend_from_slice(&other.loopback_ports);
    }
    c.loopback_ports.sort();
    c.loopback_ports.dedup();
    Some(c)
}
fn sockets(c: &Client, id: u32, taken: u64, entries: &[SocketEntry]) {
    let chunks = entries.len().div_ceil(16384).max(1);
    for chunk in 0..chunks {
        let start = chunk * 16384;
        let end = (start + 16384).min(entries.len());
        if !c.send(&HelperMsg::SocketTable(SocketTable {
            request_id: id,
            taken_at_us: taken,
            chunk: chunk as u16,
            chunks: chunks as u16,
            entries: entries[start..end].to_vec(),
        })) {
            break;
        }
    }
}
fn processes(c: &Client, id: u32, infos: &[ProcInfoEntry]) {
    for chunk in infos.chunks(256) {
        if !c.send(&HelperMsg::ProcessInfo(ProcessInfoMsg {
            request_id: id,
            infos: chunk.to_vec(),
        })) {
            break;
        }
    }
}
pub fn run() -> io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let dev = cfg!(debug_assertions)
        && args
            .iter()
            .eq(["run", "--dev"].iter().map(std::ffi::OsStr::new));
    if !args.is_empty() && !dev {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let boot = super::sys::setup()?;
    let listener = super::sys::listener(dev)?;
    serve::<queue::Queue>(listener, boot, dev, super::sys::should_stop)
}
fn serve<S: Source>(
    listener: std::os::unix::net::UnixListener,
    boot: u64,
    dev: bool,
    stopped: impl Fn() -> bool,
) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    let (mut clients, mut next) = (BTreeMap::<u64, Client>::new(), 0u64);
    let (events, incoming) = mpsc::sync_channel::<Event>(64);
    let (mut capture, mut effective) = (None::<S>, None::<CaptureConfig>);
    let (started, mut idle, mut stats_at, mut batch_at) = (
        Instant::now(),
        Instant::now(),
        Instant::now(),
        Instant::now(),
    );
    let (mut batch, mut bytes) = (Vec::<(u64, PacketRecord)>::new(), 0usize);
    let mut batch_procs = BTreeMap::<(i32, i32), PktapProc>::new();
    let mut last_interfaces = Vec::new();
    let mut snapshot: Snapshot = (vec![], vec![]);
    let mut taken = 0;
    let mut socket_ms = 0;
    let (request, requests) = mpsc::sync_channel::<()>(1);
    let (returner, updates) = mpsc::sync_channel(1);
    thread::spawn(move || {
        while requests.recv().is_ok() {
            let at = Instant::now();
            if let Ok(result) = S::snapshot() {
                let _ = returner.try_send((now(), result, at.elapsed().as_millis() as u32));
            }
        }
    });
    let mut last_request = Instant::now() - Duration::from_secs(10);
    let mut version_mismatch = BTreeMap::new();
    loop {
        if stopped() {
            break;
        }
        if clients.is_empty() && idle.elapsed() >= Duration::from_secs(60) {
            break;
        }
        if let Ok((mut stream, _)) = listener.accept() {
            if clients.len() >= CLIENTS {
                let _ = write_helper(&mut stream, &error(4, true));
            } else {
                next = next.wrapping_add(1);
                if let Ok(client) = accept::<S>(stream, next, dev, events.clone()) {
                    clients.insert(next, client);
                }
            }
        }
        for _ in 0..64 {
            let Ok(e) = incoming.try_recv() else {
                break;
            };
            let (id, msg) = match e {
                Event::Closed(id) => {
                    clients.remove(&id);
                    version_mismatch.remove(&id);
                    idle = Instant::now();
                    continue;
                }
                Event::Message(id, msg) => (id, msg),
            };
            let Some(c) = clients.get_mut(&id) else {
                continue;
            };
            if c.closing {
                continue;
            }
            if !c.hello {
                if let ClientMsg::Hello(h) = msg {
                    c.hello = true;
                    c.compatible =
                        h.proto_version == PROTO_VERSION && h.client_version == version();
                    c.send(&HelperMsg::HelloAck(HelloAck {
                        proto_version: PROTO_VERSION,
                        helper_version: version(),
                        caps: CAP_PKTAP_V2,
                        boot_id: boot,
                        capture_running: capture.is_some(),
                    }));
                    if !c.compatible {
                        version_mismatch.insert(id, Instant::now());
                    }
                } else {
                    c.send(&error(3, true));
                    c.disconnect();
                }
                continue;
            }
            if !c.compatible && !matches!(msg, ClientMsg::Shutdown(_)) {
                c.send(&error(2, true));
                c.disconnect();
                continue;
            }
            match msg {
                ClientMsg::Hello(_) => {
                    c.send(&error(3, true));
                    c.disconnect();
                }
                ClientMsg::Shutdown(s) if matches!(s.reason, 1 | 2) || (dev && s.reason == 3) => {
                    for other in clients.values() {
                        other.send(&error(7, true));
                    }
                    return Ok(());
                }
                ClientMsg::Shutdown(_) => {
                    c.send(&error(3, true));
                    c.disconnect();
                }
                ClientMsg::StartCapture(conf) => {
                    c.config = Some(conf);
                    if let Some(cap) = capture.as_ref() {
                        c.send(&HelperMsg::CaptureStarted(cap.started()));
                        c.send(&HelperMsg::InterfacesChanged {
                            interfaces: cap.interfaces().to_vec(),
                        });
                        if taken != 0 {
                            sockets(c, 0, taken, &snapshot.0);
                            processes(c, 0, &snapshot.1);
                        }
                    }
                }
                ClientMsg::StopCapture => {
                    c.config = None;
                    c.send(&HelperMsg::CaptureStopped { reason: 1 });
                }
                ClientMsg::Ping { nonce } => {
                    c.send(&HelperMsg::Pong { nonce });
                }
                ClientMsg::SetLoopbackPorts { ports } => {
                    if let Some(ref mut conf) = c.config {
                        conf.loopback_ports = ports;
                    }
                }
                ClientMsg::RequestSocketTable { request_id } => {
                    if c.config.is_some() {
                        sockets(c, request_id, taken, &snapshot.0);
                        if last_request.elapsed() >= Duration::from_millis(250) {
                            let _ = request.try_send(());
                            last_request = Instant::now();
                        }
                    }
                }
                ClientMsg::RequestProcessInfo { request_id, pids } => {
                    if c.config.is_some() {
                        let items = snapshot
                            .1
                            .iter()
                            .filter(|p| pids.contains(&p.pid))
                            .cloned()
                            .collect::<Vec<_>>();
                        processes(c, request_id, &items);
                    }
                }
            }
        }
        version_mismatch.retain(|id, at| {
            if at.elapsed() >= Duration::from_secs(10) {
                if let Some(c) = clients.get_mut(id) {
                    c.disconnect();
                }
                false
            } else {
                true
            }
        });
        let wanted = merge(&clients);
        if wanted != effective {
            drop(capture.take());
            batch.clear();
            batch_procs.clear();
            bytes = 0;
            last_interfaces.clear();
            effective = wanted.clone();
            if let Some(conf) = wanted {
                match S::open(&conf) {
                    Ok(cap) => {
                        for c in clients.values().filter(|c| c.config.is_some()) {
                            c.send(&HelperMsg::CaptureStarted(cap.started()));
                        }
                        capture = Some(cap);
                        let _ = request.try_send(());
                        last_request = Instant::now();
                    }
                    Err(_) => {
                        for c in clients.values_mut().filter(|c| c.config.is_some()) {
                            c.send(&error(6, false));
                            c.config = None;
                        }
                        effective = None;
                    }
                }
            }
        }
        let Some(cap) = capture.as_mut() else {
            thread::sleep(Duration::from_millis(5));
            continue;
        };
        if last_interfaces != cap.interfaces() {
            last_interfaces = cap.interfaces().to_vec();
            for c in clients.values().filter(|c| c.config.is_some()) {
                c.send(&HelperMsg::InterfacesChanged {
                    interfaces: last_interfaces.clone(),
                });
            }
        }
        if last_request.elapsed()
            >= Duration::from_millis(
                effective
                    .as_ref()
                    .map_or(2000, |e| e.socket_table_interval_ms) as u64,
            )
        {
            let _ = request.try_send(());
            last_request = Instant::now();
        }
        if let Ok((t, data, elapsed)) = updates.try_recv() {
            socket_ms = elapsed;
            snapshot = data;
            taken = t;
            for c in clients.values().filter(|c| c.config.is_some()) {
                sockets(c, 0, taken, &snapshot.0);
                processes(c, 0, &snapshot.1);
            }
        }
        match cap.next_packet() {
            Ok(Some((time, packet))) => {
                if let Some(p) = cap.last_process() {
                    batch_procs
                        .entry((p.pid, p.epid))
                        .or_insert_with(|| p.clone());
                }
                bytes += 96 + packet.payload.as_ref().map_or(0, |b| b.len());
                batch.push((time, packet));
            }
            Err(_) => {
                for c in clients.values_mut().filter(|c| c.config.is_some()) {
                    c.send(&HelperMsg::CaptureStopped { reason: 2 });
                    c.config = None;
                }
                continue;
            }
            Ok(None) => {}
        }
        if !batch.is_empty()
            && (bytes >= 512 * 1024
                || batch.len() >= 8192
                || batch_at.elapsed() >= Duration::from_millis(50))
        {
            let base = batch.iter().map(|v| v.0).min().unwrap();
            let mut records = Vec::with_capacity(batch.len());
            for (t, mut p) in batch.drain(..) {
                p.ts_off_us = (t - base).try_into().unwrap_or(u32::MAX);
                records.push(p);
            }
            let procs: Vec<_> = std::mem::take(&mut batch_procs).into_values().collect();
            for c in clients.values_mut().filter(|c| c.config.is_some()) {
                c.batch(base, &records, &procs);
            }
            bytes = 0;
            batch_at = Instant::now();
        }
        if stats_at.elapsed() >= Duration::from_secs(1) {
            let mut stats = cap.stats();
            super::sys::resource_stats(&mut stats);
            stats.socket_table_ms = socket_ms;
            stats.uptime_s = started.elapsed().as_secs() as u32;
            for c in clients.values().filter(|c| c.config.is_some()) {
                stats.client_drops = c.drops;
                stats.records_out = c.records;
                c.send(&HelperMsg::Stats(stats.clone()));
            }
            stats_at = Instant::now();
        }
    }
    for c in clients.values() {
        c.send(&error(7, true));
    }
    Ok(())
}
