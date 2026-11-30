use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{Receiver, TrySendError},
};
const CAPACITY: usize = 65_536;
const PAYLOAD_BUDGET: usize = 24 * 1024 * 1024;
type Item = (u64, PacketRecord, Option<Arc<PktapProc>>);
#[derive(Clone)]
struct Metadata {
    revision: u64,
    started: CaptureStarted,
    interfaces: Vec<InterfaceInfo>,
    stats: HelperStats,
}
pub(super) struct Queue {
    rx: Receiver<Item>,
    count: Arc<AtomicUsize>,
    payload: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<Metadata>>,
    meta: Metadata,
    last: Option<Arc<PktapProc>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Source for Queue {
    fn authorize(stream: &UnixStream, dev: bool) -> io::Result<()> {
        ng_procinfo::authenticate_client(stream, dev)
    }
    fn snapshot() -> io::Result<Snapshot> {
        ng_procinfo::snapshot()
    }
    fn open(config: &CaptureConfig) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(CAPACITY);
        let (setup, init) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let count = Arc::new(AtomicUsize::new(0));
        let payload = Arc::new(AtomicUsize::new(0));
        let config = config.clone();
        let quit = stop.clone();
        let depth = count.clone();
        let bytes = payload.clone();
        let worker = thread::spawn(move || {
            let mut source = match LiveCapture::open(&config) {
                Ok(c) => c,
                Err(e) => {
                    let _ = setup.send(Err(e));
                    return;
                }
            };
            let make_meta = |s: &LiveCapture| Metadata {
                revision: 0,
                started: s.started(),
                interfaces: s.interfaces().to_vec(),
                stats: s.stats(),
            };
            let shared = Arc::new(Mutex::new(make_meta(&source)));
            if setup.send(Ok(shared.clone())).is_err() {
                return;
            }
            let mut refresh = Instant::now();
            let (mut dropped, mut shed, mut high) = (0u64, 0u64, 0u32);
            let mut last: Option<Arc<PktapProc>> = None;
            while !quit.load(Ordering::Relaxed) {
                match source.next_packet() {
                    Ok(Some((ts, mut packet))) => {
                        let queued = depth.fetch_add(1, Ordering::Relaxed);
                        if (queued >= CAPACITY * 3 / 4
                            || bytes.load(Ordering::Relaxed) >= PAYLOAD_BUDGET)
                            && packet.payload.take().is_some()
                        {
                            packet.flags |= PKT_PAYLOAD_SHED;
                            shed += 1;
                        }
                        let size = packet.payload.as_ref().map_or(0, |v| v.len());
                        bytes.fetch_add(size, Ordering::Relaxed);
                        match source.last_process() {
                            None => last = None,
                            Some(p) if last.as_deref() != Some(p) => {
                                last = Some(Arc::new(p.clone()))
                            }
                            _ => {}
                        }
                        match tx.try_send((ts, packet, last.clone())) {
                            Ok(()) => high = high.max((queued + 1) as u32),
                            Err(e) => {
                                depth.fetch_sub(1, Ordering::Relaxed);
                                bytes.fetch_sub(size, Ordering::Relaxed);
                                if matches!(e, TrySendError::Disconnected(_)) {
                                    break;
                                }
                                dropped += 1;
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(_) => break,
                }
                if refresh.elapsed() >= Duration::from_millis(250) {
                    let mut meta = make_meta(&source);
                    meta.stats.records_dropped = dropped;
                    meta.stats.payload_shed = shed;
                    meta.stats.queue_high_water = high;
                    if let Ok(mut dest) = shared.lock() {
                        meta.revision = dest.revision.wrapping_add(1);
                        *dest = meta;
                    }
                    refresh = Instant::now();
                }
            }
        });
        let shared = init
            .recv()
            .map_err(|_| io::Error::other("capture worker stopped"))??;
        let meta = shared
            .lock()
            .map_err(|_| io::Error::other("capture metadata unavailable"))?
            .clone();
        Ok(Self {
            rx,
            count,
            payload,
            stop,
            shared,
            meta,
            last: None,
            worker: Some(worker),
        })
    }
    fn interfaces(&self) -> &[InterfaceInfo] {
        &self.meta.interfaces
    }
    fn started(&self) -> CaptureStarted {
        self.meta.started.clone()
    }
    fn stats(&self) -> HelperStats {
        self.meta.stats.clone()
    }
    fn last_process(&self) -> Option<&PktapProc> {
        self.last.as_deref()
    }
    fn next_packet(&mut self) -> io::Result<Option<(u64, PacketRecord)>> {
        if let Ok(meta) = self.shared.try_lock()
            && meta.revision != self.meta.revision
        {
            self.meta = meta.clone();
        }
        match self.rx.recv_timeout(Duration::from_millis(5)) {
            Ok((ts, p, proc)) => {
                self.count.fetch_sub(1, Ordering::Relaxed);
                self.payload
                    .fetch_sub(p.payload.as_ref().map_or(0, |v| v.len()), Ordering::Relaxed);
                self.last = proc;
                Ok(Some((ts, p)))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(_) => Err(io::Error::other("capture worker exited")),
        }
    }
}
impl Drop for Queue {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
