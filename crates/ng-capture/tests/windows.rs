use ng_capture::PacketProcessor;
use ng_proto::CaptureConfig;
#[test]
fn loopback_keeps_each_outgoing_copy_and_unmatched_incoming_observations() {
    let mut p = PacketProcessor::new(CaptureConfig {
        loopback: ng_proto::LoopbackMode::Full,
        ..Default::default()
    });
    let mut tap = vec![0; 108];
    tap[0] = 108;
    tap[4] = 1;
    tap[8] = 12;
    tap[12..15].copy_from_slice(b"lo0");
    tap.extend(packet(52000, 80, b"fixture", true));
    let mut check = |direction, time, want| {
        tap[36] = direction;
        assert_eq!(p.process(258, &tap, time, 1).is_some(), want);
    };
    check(2, 0, true);
    check(1, 9, false);
    check(1, 10, true);
    check(2, 20, true);
    check(1, 2021, true);
    check(0, 2022, true);
    assert_eq!(p.stats.loopback_filtered, 1);
}
fn packet(src: u16, dst: u16, payload: &[u8], tcp: bool) -> Vec<u8> {
    let header = if tcp { 40 } else { 28 };
    let size = header + payload.len();
    let mut ip = vec![0; size];
    ip[0] = 0x45;
    ip[2..4].copy_from_slice(&(size as u16).to_be_bytes());
    ip[9] = if tcp { 6 } else { 17 };
    ip[12..16].copy_from_slice(&[192, 0, 2, 1]);
    ip[16..20].copy_from_slice(&[198, 51, 100, 1]);
    ip[20..22].copy_from_slice(&src.to_be_bytes());
    ip[22..24].copy_from_slice(&dst.to_be_bytes());
    if tcp {
        ip[32] = 0x50;
    } else {
        ip[24..26].copy_from_slice(&((payload.len() + 8) as u16).to_be_bytes());
    }
    ip[header..].copy_from_slice(payload);
    ip
}
#[test]
fn limits_both_payload_bytes_and_datagram_counts() {
    let mut p = PacketProcessor::new(CaptureConfig::default());
    p.local_addrs.push("192.0.2.1".parse().unwrap());
    let tcp = packet(52000, 443, &vec![0; 5000], true);
    let mut lengths = vec![];
    for i in 0..3 {
        lengths.push(
            p.process(101, &tcp, i, 1)
                .unwrap()
                .payload
                .map_or(0, |p| p.len()),
        );
    }
    assert_eq!(lengths, [4096, 4096, 0]);
    for i in 0..6 {
        let v = p
            .process(101, &packet(52000, 443, b"x", false), i, 1)
            .unwrap();
        assert_eq!(v.payload.is_some(), i < 4);
    }
    for i in 0..6 {
        assert!(
            p.process(101, &packet(53, 54123, b"x", false), i, 1)
                .unwrap()
                .payload
                .is_some()
        );
    }
    assert!(
        p.process(101, &packet(5353, 5353, b"x", false), 7, 1)
            .unwrap()
            .payload
            .is_none()
    );
}
