use super::*;
use ng_capture::PacketProcessor;
use ng_decode::PcapReader;
use std::{
    fs,
    os::unix::{fs::DirBuilderExt, net::UnixListener},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
const PCAP: &[u8] = include_bytes!("../../../../fixtures/pcap/synthetic-terminal-http.pcap");
static COUNTER: AtomicU64 = AtomicU64::new(1);
struct PcapReplayCapture {
    config: CaptureConfig,
    reader: PcapReader<&'static [u8]>,
    processor: PacketProcessor,
}
impl Source for PcapReplayCapture {
    fn authorize(s: &UnixStream, _: bool) -> io::Result<()> {
        crate::sys::test_peer(s)
    }
    fn open(c: &CaptureConfig) -> io::Result<Self> {
        Ok(Self {
            config: c.clone(),
            reader: PcapReader::new(PCAP)?,
            processor: PacketProcessor::new(c.clone()),
        })
    }
    fn snapshot() -> io::Result<Snapshot> {
        Ok((
            vec![SocketEntry {
                pid: 500,
                proto: 6,
                local: "192.0.2.10:52345".parse().unwrap(),
                remote: Some("203.0.113.9:80".parse().unwrap()),
                tcp_state: 4,
                so_handle: 1,
            }],
            vec![],
        ))
    }
    fn interfaces(&self) -> &[InterfaceInfo] {
        &[]
    }
    fn started(&self) -> CaptureStarted {
        CaptureStarted {
            mode: CaptureMode::Pktap,
            dlt: 258,
            handles: vec!["fixture".into()],
            effective: self.config.clone(),
        }
    }
    fn stats(&self) -> HelperStats {
        HelperStats::default()
    }
    fn next_packet(&mut self) -> io::Result<Option<(u64, PacketRecord)>> {
        match self.reader.next_packet()? {
            Some(packet) => {
                let ts = packet.ts_us;
                Ok(self
                    .processor
                    .process(self.reader.dlt, &packet.data, ts, 1)
                    .map(|r| (ts, r)))
            }
            None => {
                thread::sleep(Duration::from_millis(2));
                Ok(None)
            }
        }
    }
}

struct Harness {
    dir: PathBuf,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<io::Result<()>>>,
}
impl Harness {
    fn start() -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = PathBuf::from(format!("/tmp/netglobe-test-{}-{id}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let listener = UnixListener::bind(dir.join("peer")).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = thread::spawn(move || {
            serve::<PcapReplayCapture>(listener, id, false, || flag.load(Ordering::Relaxed))
        });
        Self {
            dir,
            stop,
            handle: Some(handle),
        }
    }
    fn connect(&self, proto: u16) -> (UnixStream, HelloAck) {
        let mut s = UnixStream::connect(self.dir.join("peer")).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        // The server may accept before the first byte is available.
        thread::sleep(Duration::from_millis(25));
        write_client(
            &mut s,
            &ClientMsg::Hello(Hello {
                proto_version: proto,
                client_version: version(),
                client_pid: std::process::id() as i32,
            }),
        )
        .unwrap();
        let HelperMsg::HelloAck(ack) = read_helper(&mut s).unwrap() else {
            panic!("expected hello acknowledgement")
        };
        (s, ack)
    }
}
impl Drop for Harness {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.handle.take() {
            let _ = thread.join();
        }
        let _ = fs::remove_file(self.dir.join("peer"));
        let _ = fs::remove_dir(&self.dir);
    }
}

#[test]
fn real_service_negotiates_versions_and_replays_to_two_clients() {
    let h = Harness::start();
    let (mut a, ack) = h.connect(PROTO_VERSION);
    assert_eq!(ack.helper_version, version());
    let (mut old, _) = h.connect(0);
    write_client(&mut old, &ClientMsg::StartCapture(Default::default())).unwrap();
    assert!(matches!(
        read_helper(&mut old).unwrap(),
        HelperMsg::Error(ErrorMsg { code: 2, .. })
    ));
    write_client(&mut a, &ClientMsg::StartCapture(Default::default())).unwrap();
    let (mut batch, mut table) = (false, false);
    for _ in 0..20 {
        match read_helper(&mut a).unwrap() {
            HelperMsg::PacketBatch(b) => {
                batch |= b.records.iter().any(|p| p.pid == 500);
            }
            HelperMsg::SocketTable(t) => {
                table |= t.entries.iter().any(|p| p.pid == 500);
            }
            _ => {}
        }
        if batch && table {
            break;
        }
    }
    assert!(batch && table);
    let (mut b, _) = h.connect(PROTO_VERSION);
    write_client(
        &mut b,
        &ClientMsg::StartCapture(CaptureConfig {
            snaplen: 8192,
            ..Default::default()
        }),
    )
    .unwrap();
    let mut union = false;
    for _ in 0..20 {
        if let HelperMsg::CaptureStarted(c) = read_helper(&mut a).unwrap()
            && c.effective.snaplen == 8192
        {
            union = true;
            break;
        }
    }
    assert!(union);
    let boot = ack.boot_id;
    drop(h);
    let h = Harness::start();
    let (_, ack) = h.connect(PROTO_VERSION);
    assert_ne!(ack.boot_id, boot);
}
#[test]
fn slow_sender_gaps_are_visible_without_stalling_other_clients() {
    fn client() -> (Client, mpsc::Receiver<Vec<u8>>, UnixStream) {
        let (tx, rx) = mpsc::sync_channel(1);
        let (stream, peer) = UnixStream::pair().unwrap();
        (
            Client {
                tx,
                stream,
                hello: true,
                compatible: true,
                closing: false,
                config: Some(Default::default()),
                seq: 0,
                drops: 0,
                records: 0,
            },
            rx,
            peer,
        )
    }
    let (mut slow, queue, _slow) = client();
    let (mut fast, quick, _fast) = client();
    slow.batch(0, &[], &[]);
    slow.batch(1, &[], &[]);
    fast.batch(1, &[], &[]);
    assert_eq!(slow.drops, 1);
    assert_eq!(fast.drops, 0);
    assert!(quick.try_recv().is_ok());
    let first = queue.recv().unwrap();
    assert!(matches!(
        read_helper(&mut first.as_slice()).unwrap(),
        HelperMsg::PacketBatch(PacketBatch { seq: 0, .. })
    ));
    slow.batch(2, &[], &[]);
    let next = queue.recv().unwrap();
    assert!(matches!(
        read_helper(&mut next.as_slice()).unwrap(),
        HelperMsg::PacketBatch(PacketBatch { seq: 2, .. })
    ));
}

#[test]
fn production_service_refuses_unsigned_local_peer_before_hello() {
    let (mut client, server) = UnixStream::pair().unwrap();
    let (events, received) = mpsc::sync_channel(1);
    let error = accept::<queue::Queue>(server, 1, false, events)
        .err()
        .expect("test executable must not pass production authentication");
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert!(matches!(
        read_helper(&mut client).unwrap(),
        HelperMsg::Error(ErrorMsg {
            code: 1,
            fatal: true,
            ..
        })
    ));
    assert!(received.try_recv().is_err());
}
