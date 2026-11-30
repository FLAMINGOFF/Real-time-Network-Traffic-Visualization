use super::{Engine, Packet};
use ng_proto::{Dir, PacketRecord, SocketEntry, TcpMeta};
use std::net::SocketAddr;
fn packet(
    time: u64,
    endpoints: (&str, &str),
    pid: i32,
    tcp: Option<u32>,
    out: bool,
    bytes: &[u8],
) -> Packet {
    let src: SocketAddr = endpoints.0.parse().unwrap();
    let dst: SocketAddr = endpoints.1.parse().unwrap();
    Packet {
        new_interface: None,
        ts_us: time,
        comm: format!("proc{pid}"),
        record: PacketRecord {
            ts_off_us: 0,
            iface: 1,
            dir: if out { Dir::Out } else { Dir::In },
            src: src.ip(),
            dst: dst.ip(),
            sport: src.port(),
            dport: dst.port(),
            proto: if tcp.is_some() { 6 } else { 17 },
            tcp: tcp.map(|seq| TcpMeta {
                seq,
                ack: 0,
                flags: 16,
                window: 1024,
            }),
            pid,
            epid: 0,
            flags: 0,
            ip_len: 40 + bytes.len() as u32,
            l4_len: bytes.len() as u32,
            payload: (!bytes.is_empty()).then(|| bytes.to_vec().into()),
        },
    }
}
fn dns(answer: bool, id: u16) -> Vec<u8> {
    let mut b = vec![];
    for v in [
        id,
        if answer { 0x8180 } else { 0x0100 },
        1,
        u16::from(answer),
        0,
        0,
    ] {
        b.extend(v.to_be_bytes());
    }
    b.extend(b"\x07fixture\x07example\0\0\x01\0\x01");
    if answer {
        b.extend([0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 93, 184, 216, 34]);
    }
    b
}
#[test]
fn local_proxy_links_only_an_observed_listener_and_matching_destination_port() {
    let mut e = Engine::new();
    let at = 1_000_000;
    e.update_sockets(vec![SocketEntry {
        pid: 200,
        proto: 6,
        local: "127.0.0.1:7890".parse().unwrap(),
        remote: None,
        tcp_state: 1,
        so_handle: 0,
    }]);
    e.ingest(packet(
        at,
        ("127.0.0.1:50300", "127.0.0.1:7890"),
        100,
        Some(10),
        true,
        b"CONNECT 93.184.216.34:443 HTTP/1.1\r\n\r\n",
    ));
    e.ingest(packet(
        at + 10_000,
        ("10.0.0.2:50200", "93.184.216.34:8443"),
        200,
        Some(20),
        true,
        b"",
    ));
    e.ingest(packet(
        at + 20_000,
        ("10.0.0.2:50201", "93.184.216.34:443"),
        200,
        Some(30),
        true,
        b"",
    ));
    e.advance(at + 100_000);
    let rows = e.flow_rows();
    let inner = &rows[0];
    let wrong = &rows[1];
    let outer = &rows[2];
    assert!(inner.proxy_leg);
    assert_eq!(inner.linked_flow_id, Some(outer.flow_id));
    assert_eq!(outer.linked_flow_id, Some(inner.flow_id));
    assert_eq!(outer.app_id, inner.app_id);
    assert_ne!(outer.app_id, wrong.app_id);
    assert_eq!((outer.confidence, outer.pid), (60, 200));
    assert_eq!(outer.path, "proxy");
    assert!(outer.proxy_app.is_some());
}
#[test]
fn dns_requires_matching_transaction_after_warmup_and_reassembles_tcp() {
    for tcp in [true, false] {
        let mut e = Engine::new();
        let q = ("192.0.2.1:52000", "8.8.8.8:53");
        let a = (q.1, q.0);
        e.ingest(packet(
            1,
            ("192.0.2.1:51000", "203.0.113.1:123"),
            3,
            None,
            true,
            b"",
        ));
        let send = |e: &mut Engine, time, data: Vec<u8>, out| {
            let ends = if out { q } else { a };
            if tcp {
                let mut framed = (data.len() as u16).to_be_bytes().to_vec();
                framed.extend(data);
                let seq = if time == 12_000_000 {
                    100
                } else if time == 13_000_000 {
                    1
                } else {
                    100 + 2 + dns(true, 5).len() as u32
                };
                e.ingest(packet(time, ends, 3, Some(seq), out, &framed[..6]));
                e.ingest(packet(
                    time + 1000,
                    ends,
                    3,
                    Some(seq + 6),
                    out,
                    &framed[6..],
                ));
            } else {
                e.ingest(packet(time, ends, 3, None, out, &data));
            }
        };
        send(&mut e, 12_000_000, dns(true, 5), false);
        assert!(e.names.is_empty());
        send(&mut e, 13_000_000, dns(false, 9), true);
        send(&mut e, 14_000_000, dns(true, 9), false);
        e.ingest(packet(
            14_010_000,
            ("192.0.2.1:51500", "93.184.216.34:443"),
            3,
            Some(10),
            true,
            b"",
        ));
        let row = e
            .flow_rows()
            .into_iter()
            .find(|r| r.remote_port == 443)
            .unwrap();
        assert_eq!(row.host.as_deref(), Some("fixture.example"));
        assert_eq!(row.name_source, "dns");
    }
}
#[test]
fn rtt_consistency_requires_direct_path_and_accounts_for_origin_radius() {
    let mut f = super::model::Flow::new(
        1,
        super::Key {
            proto: 6,
            local: "10.0.0.1:50200".parse().unwrap(),
            remote: "8.2.4.6:443".parse().unwrap(),
        },
        1,
        ng_geo::GeoInfo {
            lat: Some(50.1),
            lon: Some(8.7),
            accuracy_km: Some(100.),
            ..Default::default()
        },
    );
    f.row.initiated_locally = Some(true);
    f.row.rtt_us = Some(8000);
    f.row.path = "vpn".into();
    f.check_rtt(Some((31.2, 121.5, 1500.)));
    assert_eq!(f.row.rtt_consistency, "unchecked");
    f.row.path = "direct".into();
    f.check_rtt(Some((31.2, 121.5, 1500.)));
    assert_eq!(f.row.rtt_consistency, "impossible");
    assert!(f.row.location_uncertain);
}
