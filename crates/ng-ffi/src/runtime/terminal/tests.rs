use super::*;
use std::fs::{self, DirBuilder, Permissions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt, symlink};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

static SERIAL: AtomicU64 = AtomicU64::new(0);

pub(super) struct Session(pub(super) std::path::PathBuf);
impl Session {
    pub(super) fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "ng-terminal-test-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        DirBuilder::new().mode(0o700).create(&path).unwrap();
        assert!(
            Command::new("/usr/bin/mkfifo")
                .args(["-m", "600"])
                .arg(path.join("packets"))
                .status()
                .unwrap()
                .success()
        );
        Self(path)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn only_accepts_private_fifos_and_observes_writer_closure() {
    let session = Session::new();
    let path = session.0.join("packets");
    let stop = AtomicBool::new(false);
    let mut input = Pipe::open(&path, &stop).unwrap();
    let mut writer = OpenOptions::new().write(true).open(&path).unwrap();
    writer.write_all(b"N").unwrap();
    let mut marker = [0];
    input.read_exact(&mut marker).unwrap();
    assert_eq!(marker, [b'N']);
    drop(writer);
    assert_eq!(input.read(&mut marker).unwrap(), 0);
    let alias = session.0.join("alias");
    symlink(&path, &alias).unwrap();
    assert!(Pipe::open(&alias, &stop).is_err());
    let ordinary = session.0.join("file");
    fs::write(&ordinary, b"").unwrap();
    assert!(Pipe::open(&ordinary, &stop).is_err());
    fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
    assert!(Pipe::open(&path, &stop).is_err());
}

#[test]
fn cancellable_even_if_no_writer_or_partial_header() {
    for partial in [false, true] {
        let session = Session::new();
        let path = session.0.join("packets");
        let stop = Arc::new(AtomicBool::new(false));
        std::thread::scope(|s| {
            let mut input = Pipe::open(&path, &stop).unwrap();
            let writer = if partial {
                let mut writer = OpenOptions::new().write(true).open(&path).unwrap();
                writer.write_all(b"N").unwrap();
                Some(writer)
            } else {
                None
            };
            let join = s.spawn(move || input.read_exact(&mut [0; 32]));
            stop.store(true, Ordering::Release);
            assert!(join.join().unwrap().is_err());
            drop(writer);
        });
    }
}

fn engine_for(session: &Session) -> crate::NgEngine {
    let engine = create_engine(session, Default::default());
    assert_eq!(engine.start(), crate::NG_OK);
    engine
}

pub(super) fn create_engine(session: &Session, resources: std::path::PathBuf) -> crate::NgEngine {
    let config = super::super::Config {
        kind: crate::NG_SOURCE_TERMINAL,
        flags: crate::NG_CFG_IN_MEMORY_STORE,
        arg: session.0.join("packets").to_string_lossy().into_owned(),
        version: "test".into(),
        data: std::path::PathBuf::new(),
        resources,
        locale: "en".into(),
        timezone: "UTC".into(),
    };
    crate::NgEngine::create(config, None).unwrap()
}

fn wait_for(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the terminal capture"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn denied_producer_is_reported_and_source_can_stop_while_idle() {
    let session = Session::new();
    let engine = engine_for(&session);
    let mut relay = OpenOptions::new()
        .write(true)
        .open(session.0.join("packets"))
        .unwrap();
    relay.write_all(b"N").unwrap();
    drop(relay); // User cancelled sudo before tcpdump emitted a pcap header.
    wait_for(|| engine.shared.source_state.load(Ordering::Acquire) == 3);
    assert_eq!(engine.stop(), crate::NG_OK);
}

#[test]
fn foreground_snapshot_preserves_the_rfc9001_client_initial() {
    // A complete 1200-byte QUIC Initial in an outgoing IPv4/UDP record.
    // These bytes go straight to a private FIFO; no datagram is transmitted.
    let initial = include_bytes!("../../../../ng-parse/tests/vectors/rfc9001-client-initial.bin");
    assert_eq!(initial.len(), 1200);
    let mut ip = vec![
        0x45, 0, 0x04, 0xcc, 0, 1, 0, 0, 64, 17, 0xcc, 0xe3, 127, 0, 0, 1, 198, 51, 100, 8, 0xd0,
        0, 1, 0xbb, 0x04, 0xb8, 0, 0,
    ];
    ip.extend(initial);
    let session = Session::new();
    let engine = engine_for(&session);
    let mut relay = OpenOptions::new()
        .write(true)
        .open(session.0.join("packets"))
        .unwrap();
    relay.write_all(b"N").unwrap();
    let snaplen = crate::sys::ng_capture_default_snaplen();
    let original_len = ip.len() as u32;
    ip.truncate(snaplen as usize); // tcpdump -s applies before writing to the pipe.
    let packet = ng_decode::PcapPacket {
        data: ip,
        original_len,
        ts_us: super::super::now_us(),
    };
    ng_decode::PcapWriter::new(&mut relay, 101, snaplen)
        .unwrap()
        .write_packet(&packet)
        .unwrap();
    wait_for(|| {
        engine
            .shared
            .engine
            .lock()
            .unwrap()
            .flow_rows()
            .iter()
            .any(|row| row.host.as_deref() == Some("example.com") && row.name_source == "quicSni")
    });
    assert_eq!(engine.shared.source_state.load(Ordering::Acquire), 1);
    drop(relay);
    assert_eq!(engine.stop(), crate::NG_OK);
}

#[test]
#[ignore = "opt-in; captures only one generated UDP tuple on lo0"]
fn system_tcpdump_stream_matches_the_controlled_socket_before_eof() {
    use std::net::UdpSocket;
    use std::process::Stdio;
    // Both endpoints are bound by this test before the kernel filter is built.
    let source = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let sink = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let from = source.local_addr().unwrap();
    let to = sink.local_addr().unwrap();
    source.connect(to).unwrap();
    sink.connect(from).unwrap();
    let filter = format!(
        "udp and src host 127.0.0.1 and dst host 127.0.0.1 and src port {} and dst port {}",
        from.port(),
        to.port()
    );
    let hosted = std::env::var_os("NETGLOBE_CI_SUDO_TCPDUMP").is_some();
    let mut command = if hosted {
        let mut c = Command::new("/usr/bin/sudo");
        c.args(["-n", "/usr/sbin/tcpdump"]);
        c
    } else {
        Command::new("/usr/sbin/tcpdump")
    };
    let snaplen = crate::sys::ng_capture_default_snaplen().to_string();
    let mut capture = command
        .args([
            "-n",
            "-p",
            "-U",
            "--immediate-mode",
            "-i",
            if hosted { "pktap,lo0" } else { "lo0" },
            "-s",
            &snaplen,
            "-c",
            "1",
            "-w",
            "-",
            &filter,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let session = Session::new();
    let engine = engine_for(&session);
    engine
        .shared
        .capture
        .lock()
        .unwrap()
        .loopback_ports
        .push(from.port());
    let mut relay = OpenOptions::new()
        .write(true)
        .open(session.0.join("packets"))
        .unwrap();
    relay.write_all(b"N").unwrap();
    let mut stdout = capture.stdout.take().unwrap();
    let producer = std::thread::spawn(move || {
        std::io::copy(&mut stdout, &mut relay).unwrap();
        relay
    });
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if capture.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = capture.kill();
            let _ = capture.wait();
            panic!("tcpdump did not capture the controlled four-tuple");
        }
        source
            .send(b"NetGlobe terminal capture integration")
            .unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    let output = capture.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "tcpdump failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let relay = producer.join().unwrap();
    // The read end must emit a flow while the foreground relay is still open.
    wait_for(|| {
        engine
            .shared
            .engine
            .lock()
            .unwrap()
            .flow_rows()
            .iter()
            .any(|r| {
                r.pid == std::process::id() as i32
                    && (!hosted || r.confidence == 95)
                    && [from.port(), to.port()].contains(&r.local_port)
                    && [from.port(), to.port()].contains(&r.remote_port)
                    && r.bytes_up + r.bytes_down > 0
            })
    });
    assert_eq!(engine.shared.source_state.load(Ordering::Acquire), 1);
    drop(relay);
    wait_for(|| engine.shared.source_state.load(Ordering::Acquire) == 7);
    assert_eq!(engine.stop(), crate::NG_OK);
}

fn tcp_syn() -> Vec<u8> {
    let mut ip = vec![0; 40];
    ip[0] = 0x45;
    ip[2..4].copy_from_slice(&40u16.to_be_bytes());
    ip[8] = 64;
    ip[9] = 6;
    ip[12..20].copy_from_slice(&[192, 0, 2, 1, 198, 51, 100, 1]);
    ip[20..24].copy_from_slice(&[0xc3, 0x50, 1, 0xbb]);
    ip[32..34].copy_from_slice(&[0x50, 2]);
    ip
}

fn check_owner(stream: &[u8], pid: i32, name: &str) {
    let session = Session::new();
    let engine = engine_for(&session);
    let mut relay = OpenOptions::new()
        .write(true)
        .open(session.0.join("packets"))
        .unwrap();
    relay.write_all(b"N").unwrap();
    relay.write_all(stream).unwrap();
    wait_for(|| {
        engine
            .shared
            .engine
            .lock()
            .unwrap()
            .flow_rows()
            .iter()
            .any(|r| {
                r.pid == pid
                    && r.app == name
                    && r.confidence == 95
                    && r.bytes_up == 40
                    && r.iface.as_deref() == Some("utun991")
                    && r.path == "vpn"
            })
    });
    assert_eq!(engine.shared.source_state.load(Ordering::Acquire), 1);
    drop(relay);
    assert_eq!(engine.stop(), crate::NG_OK);
}

#[test]
fn classic_pktap_v1_and_v2_retain_short_lived_process_and_tunnel() {
    let pid = 2_000_001i32; // No process entry or live socket can supply this identity.
    for (dlt, mut header) in [
        (149, {
            let mut h = vec![0; 108];
            h[0] = 108;
            h[4] = 1;
            h[8] = 12;
            h[12..19].copy_from_slice(b"utun991");
            h[36] = 2;
            h[52..56].copy_from_slice(&pid.to_le_bytes());
            h[56..66].copy_from_slice(b"RootWorker");
            h
        }),
        (258, {
            let mut h = vec![0; 60];
            h[0] = 60;
            h[3] = 40;
            h[4] = 48;
            h[6] = 12;
            h[28..32].copy_from_slice(&pid.to_le_bytes());
            h[36..40].copy_from_slice(&0x80002u32.to_le_bytes());
            h[40..47].copy_from_slice(b"utun991");
            h[48..58].copy_from_slice(b"RootWorker");
            h
        }),
    ] {
        header.extend(tcp_syn());
        let mut stream = Vec::new();
        ng_decode::PcapWriter::new(&mut stream, dlt, 4096)
            .unwrap()
            .write_packet(&ng_decode::PcapPacket {
                ts_us: super::super::now_us(),
                original_len: header.len() as u32,
                data: header,
            })
            .unwrap();
        check_owner(&stream, pid, "RootWorker");
    }
}

fn option(kind: u16, bytes: &[u8]) -> Vec<u8> {
    let mut out = kind.to_le_bytes().to_vec();
    out.extend((bytes.len() as u16).to_le_bytes());
    out.extend(bytes);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

fn block(kind: u32, body: &[u8]) -> Vec<u8> {
    assert!(body.len().is_multiple_of(4));
    let len = (body.len() as u32 + 12).to_le_bytes();
    [kind.to_le_bytes().as_slice(), &len, body, &len].concat()
}

fn apple_stream(effective: bool) -> Vec<u8> {
    let ts = super::super::now_us();
    let mut section = vec![0x4d, 0x3c, 0x2b, 0x1a, 1, 0, 0, 0];
    section.extend(u64::MAX.to_le_bytes());
    let mut stream = block(0x0a0d0d0a, &section);
    let mut iface = vec![101, 0, 0, 0, 0, 16, 0, 0];
    iface.extend(option(2, b"utun991"));
    stream.extend(block(1, &iface));
    for (pid, comm) in [
        (2_000_001u32, b"RootWorker".as_slice()),
        (2_000_002, b"AppClient"),
    ] {
        let mut p = pid.to_le_bytes().to_vec();
        p.extend(option(2, comm));
        stream.extend(block(0x80000001, &p));
    }
    let mut epb = [0u32, (ts >> 32) as u32, ts as u32, 40, 40]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    epb.extend(tcp_syn());
    epb.extend(option(2, &2u32.to_le_bytes()));
    epb.extend(option(0x8001, &0u32.to_le_bytes()));
    if effective {
        epb.extend(option(0x8003, &1u32.to_le_bytes()));
    }
    stream.extend(block(6, &epb));
    stream
}

#[test]
fn apple_pcapng_joins_kernel_processes_and_preserves_vpn_interface_before_eof() {
    check_owner(&apple_stream(false), 2_000_001, "RootWorker");
    check_owner(&apple_stream(true), 2_000_002, "AppClient");
}

#[test]
#[ignore = "run scripts/ci/terminal-pktap-probe.py on a Mac"]
fn system_pktap_attributes_an_exited_loopback_curl() {
    let pids: Vec<i32> =
        serde_json::from_str(&std::env::var("NETGLOBE_TEST_CURL_CHILDREN").unwrap()).unwrap();
    assert!(!pids.is_empty());
    let mut capture = Vec::new();
    std::io::stdin()
        .take(128 * 1024)
        .read_to_end(&mut capture)
        .unwrap();
    assert!(capture.starts_with(&PCAPNG_SECTION) && capture.len() < 128 * 1024);
    let session = Session::new();
    let engine = engine_for(&session);
    let mut relay = OpenOptions::new()
        .write(true)
        .open(session.0.join("packets"))
        .unwrap();
    relay.write_all(b"N").unwrap();
    relay.write_all(&capture).unwrap();
    let found = || {
        engine
            .shared
            .engine
            .lock()
            .unwrap()
            .flow_rows()
            .into_iter()
            .filter(|r| {
                pids.contains(&r.pid)
                    && r.app == "curl"
                    && r.confidence == 95
                    && r.bytes_up > 0
                    && r.iface.as_deref() == Some("lo0")
            })
            .count()
    };
    wait_for(|| found() > 0);
    println!(
        "NETGLOBE_PROBE {}",
        serde_json::json!({"kernelAttributedCurlFlows":found(),
        "matchesExitedChildPid":true,"matchesKernelCommandName":true,"flowPublishedBeforeFifoEof":engine.shared.source_state.load(Ordering::Acquire)==1})
    );
    drop(relay);
    assert_eq!(engine.stop(), crate::NG_OK);
}
