use ng_proto::*;
#[test]
fn frozen_cross_version_frames() {
    let version = "1.0.0+0".to_string();
    let client = [
        (
            ClientMsg::Hello(Hello {
                proto_version: 1,
                client_version: version.clone(),
                client_pid: 42,
            }),
            &include_bytes!("golden/hello.bin")[..],
        ),
        (
            ClientMsg::Shutdown(Shutdown { reason: 1 }),
            &include_bytes!("golden/shutdown.bin")[..],
        ),
    ];
    for (msg, golden) in client {
        let mut out = vec![];
        encode_client(&msg, &mut out).unwrap();
        assert_eq!(out, golden);
        assert_eq!(read_client(&mut &golden[..]).unwrap(), msg);
    }
    let helper = [
        (
            HelperMsg::HelloAck(HelloAck {
                proto_version: 1,
                helper_version: version,
                caps: 3,
                boot_id: 7,
                capture_running: false,
            }),
            &include_bytes!("golden/hello-ack.bin")[..],
        ),
        (
            HelperMsg::Error(ErrorMsg {
                code: 1,
                fatal: true,
                message: String::new(),
            }),
            &include_bytes!("golden/error.bin")[..],
        ),
    ];
    for (msg, golden) in helper {
        let mut out = vec![];
        encode_helper(&msg, &mut out).unwrap();
        assert_eq!(out, golden);
        assert_eq!(read_helper(&mut &golden[..]).unwrap(), msg);
    }
}
#[test]
fn directional_framing_rejects_corruption() {
    let msg = ClientMsg::Ping { nonce: 511 };
    let mut buf = vec![];
    encode_client(&msg, &mut buf).unwrap();
    for i in 0..buf.len() {
        assert!(read_client(&mut &buf[..i]).is_err());
    }
    assert!(read_helper(&mut &buf[..]).is_err());
    for i in [4, 5, 6, 7] {
        let mut invalid = buf.clone();
        invalid[i] = 0xff;
        assert!(read_client(&mut &invalid[..]).is_err());
    }
    assert!(matches!(
        decode_client(7, &[1, 0]),
        Err(ProtoError::TrailingBytes(1))
    ));
    assert!(parse_header(&[1, 0, 64, 0, 1, 0, 0, 0]).is_err());
}
#[test]
fn round_trip_non_frozen_messages_and_limits() {
    let clients = [
        ClientMsg::StartCapture(CaptureConfig::default()),
        ClientMsg::StopCapture,
        ClientMsg::SetLoopbackPorts { ports: vec![1080] },
        ClientMsg::RequestSocketTable { request_id: 1 },
        ClientMsg::RequestProcessInfo {
            request_id: 1,
            pids: vec![9],
        },
        ClientMsg::Ping { nonce: u64::MAX },
    ];
    let mut wire = vec![];
    for msg in &clients {
        encode_client(msg, &mut wire).unwrap();
    }
    let mut bytes = wire.as_slice();
    for msg in clients {
        assert_eq!(read_client(&mut bytes).unwrap(), msg);
    }
    assert!(bytes.is_empty());
    let helpers = [
        HelperMsg::CaptureStarted(CaptureStarted {
            mode: CaptureMode::Pktap,
            dlt: 258,
            handles: vec!["pktap,all".into()],
            effective: Default::default(),
        }),
        HelperMsg::CaptureStopped { reason: 1 },
        HelperMsg::PacketBatch(PacketBatch {
            seq: 0,
            base_ts_us: 1,
            records: vec![],
            procs: vec![],
        }),
        HelperMsg::SocketTable(SocketTable {
            request_id: 1,
            taken_at_us: 5,
            chunk: 0,
            chunks: 1,
            entries: vec![],
        }),
        HelperMsg::ProcessInfo(ProcessInfoMsg {
            request_id: 1,
            infos: vec![],
        }),
        HelperMsg::InterfacesChanged { interfaces: vec![] },
        HelperMsg::Stats(Default::default()),
        HelperMsg::Pong { nonce: 0 },
    ];
    let mut wire = vec![];
    for msg in &helpers {
        encode_helper(msg, &mut wire).unwrap();
    }
    let mut bytes = wire.as_slice();
    for msg in helpers {
        assert_eq!(read_helper(&mut bytes).unwrap(), msg);
    }
    assert!(
        encode_client(
            &ClientMsg::SetLoopbackPorts { ports: vec![0; 65] },
            &mut vec![]
        )
        .is_err()
    );
    assert!(
        encode_client(
            &ClientMsg::StartCapture(CaptureConfig {
                interfaces: InterfaceSelection::Only(vec!["en0,all".into()]),
                ..Default::default()
            }),
            &mut vec![]
        )
        .is_err()
    );
}
