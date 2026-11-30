#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    let mut engine = ng_engine::Engine::new();
    for (idx, chunk) in data.chunks(32).take(1024).enumerate() {
        if chunk.len() < 8 {
            break;
        }
        let ts_us = (idx as u64) * 100_000;
        let proto = if chunk[0] & 1 == 1 { 6 } else { 17 };
        let record = ng_proto::PacketRecord {
            ts_off_us: 0,
            iface: 1,
            dir: if chunk[0] & 2 != 0 {
                ng_proto::Dir::In
            } else {
                ng_proto::Dir::Out
            },
            proto,
            src: std::net::IpAddr::from([192, 0, 2, 1]),
            dst: std::net::IpAddr::from([203, 0, 113, chunk[1]]),
            sport: u16::from_be_bytes([chunk[2], chunk[3]]),
            dport: u16::from_be_bytes([chunk[4], chunk[5]]),
            ip_len: u32::from(chunk[6]) + 48,
            l4_len: chunk[8..].len() as u32,
            tcp: (proto == 6).then_some(ng_proto::TcpMeta {
                seq: idx as u32,
                ack: 0,
                flags: chunk[7],
                window: 40,
            }),
            pid: 1,
            epid: 0,
            flags: 0,
            payload: Some(chunk[8..].to_vec().into()),
        };
        engine.ingest(ng_engine::Packet {
            new_interface: None,
            ts_us,
            record,
            comm: "fixture".into(),
        });
        engine.advance(ts_us);
    }
    for row in engine.render_rows() {
        assert!(
            row.up_bps.is_finite()
                && row.down_bps.is_finite()
                && row.last_seen_us >= row.first_seen_us
        );
    }
});
