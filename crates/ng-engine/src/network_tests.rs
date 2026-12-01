use super::{Engine, Packet};
use ng_proto::{Dir, PacketRecord, SocketEntry, TcpMeta};
use std::net::SocketAddr;

#[test]
fn quiet_blocks_match_a_full_scan_through_resume_swap_and_expiry() {
    let mut sleeping = Engine::new();
    let mut full = Engine::new();
    for i in 0..131 {
        let remote = format!("198.18.0.{i}:443");
        for engine in [&mut sleeping, &mut full] {
            engine.ingest(packet(
                1_000_000,
                ("192.0.2.1:51005", &remote),
                7,
                None,
                true,
                b"",
            ));
        }
    }
    for (step, now) in (1..=100).map(|i| (i, 1_000_000 + i * 100_000)).chain([
        (101, 12_000_000),
        (102, 23_000_000),
        (103, 62_000_000),
        (104, 74_000_000),
    ]) {
        for engine in [&mut sleeping, &mut full] {
            if step == 101 {
                engine.ingest(packet(
                    now - 1,
                    ("192.0.2.1:51005", "198.18.0.130:443"),
                    7,
                    None,
                    true,
                    b"",
                ));
                let key = engine.by_id[&1];
                engine.retire(&key);
            }
        }
        full.block_wake_us.fill(0);
        sleeping.advance(now);
        full.advance(now);
        if step == 100 {
            assert!(sleeping.block_wake_us.iter().all(|&wake| wake > now));
        }
        assert_eq!(sleeping.activity, full.activity);
        let samples = |e: &Engine| {
            e.frame_rows()
                .map(|r| {
                    (
                        r.flow_id,
                        r.up_bps.to_bits(),
                        r.down_bps.to_bits(),
                        r.bytes_up,
                        r.bytes_down,
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(samples(&sleeping), samples(&full));
    }
    assert!(sleeping.flows.is_empty());
}

#[test]
fn resumed_rates_use_the_last_engine_tick_after_an_idle_period() {
    let mut e = Engine::new();
    let ends = ("192.0.2.1:51005", "203.0.113.1:443");
    e.ingest(packet(1_000_000, ends, 7, None, true, b""));
    e.advance(2_000_000);
    e.advance(8_000_000);
    assert_eq!(e.frame_rows().next().unwrap().up_bps, 0.);
    e.advance(9_000_000);
    e.advance(10_000_000);
    e.ingest(packet(10_050_000, ends, 7, None, true, b""));
    e.advance(10_100_000);
    let expected = (1. - (-0.1_f64).exp()) * (40. / 0.1);
    assert!((e.frame_rows().next().unwrap().up_bps - expected).abs() < 1e-10);
}

#[test]
fn rule_evaluation_wraps_in_id_order_after_a_slot_moves() {
    let mut engine = Engine::new();
    for port in 1..=2003 {
        let mut p = packet(
            1_000_000,
            ("192.0.2.1:52345", "203.0.113.1:443"),
            12,
            None,
            true,
            b"",
        );
        p.record.dport = port;
        engine.ingest(p);
    }
    engine.advance(1_100_000);
    assert_eq!(engine.eval_cursor, 2000);
    engine.advance(1_200_000);
    assert_eq!(engine.eval_cursor, 1997);
    let key = engine.by_id[&2];
    engine.retire(&key);
    engine.advance(1_300_000);
    // The remaining six tail IDs and the first 1,994 live IDs were evaluated.
    assert_eq!(engine.eval_cursor, 1995);
}

#[test]
fn sampled_rates_follow_flow_ids_across_swapped_and_sparse_slots() {
    for last_id in [5, 1000] {
        let mut engine = Engine::new();
        for i in 1..=5 {
            if i == 5 {
                engine.next_id = last_id;
            }
            let mut p = packet(
                1_000_000,
                ("192.0.2.1:52345", "203.0.113.1:443"),
                12,
                None,
                true,
                b"",
            );
            p.record.dport = i;
            engine.ingest(p);
        }
        assert!(engine.frame_rows_in_id_order());
        let second = engine.by_id[&2];
        engine.retire(&second);
        assert!(!engine.frame_rows_in_id_order());
        // The large counter makes floating-point addition order observable.
        let slot = engine.by_id[&last_id];
        engine.flows.get_mut(&slot).unwrap().row.bytes_up = 1 << 59;
        engine.advance(2_000_000);
        let sorted_sum: f64 = engine.frame_rows().map(|r| r.up_bps).sum();
        assert_eq!(
            engine.activity.back().unwrap()["up"].as_f64(),
            Some(sorted_sum)
        );

        // A sample includes the rates of flows which expire during that tick.
        // Retirement may restore the table's order before the sample is emitted.
        engine.flows.get_mut(&slot).unwrap().row.bytes_down = 59_000;
        engine.advance(61_000_000);
        assert!(engine.frame_rows_in_id_order());
        assert!(engine.flows.is_empty());
        assert_eq!(
            engine.activity.back().unwrap()["down"].as_f64(),
            Some(1000.)
        );
    }
}

#[test]
fn flow_pages_keep_sort_ties_filter_rows_and_return_complete_retired_records() {
    use serde_json::{Value, json};
    let mut engine = Engine::new();
    let query = |e: &Engine, args: Value| -> Value {
        serde_json::from_str(&e.query(&json!({"op":"flows.list","args":args}).to_string())).unwrap()
    };
    for (remote, pid) in [
        ("203.0.113.1:53", 11),
        ("203.0.113.2:53", 12),
        ("203.0.113.3:53", 12),
    ] {
        engine.ingest(packet(
            1_000_000,
            ("192.0.2.1:52345", remote),
            pid,
            None,
            true,
            b"",
        ));
    }
    let first = query(
        &engine,
        json!({"sort":{"key":"bytes","desc":true},"limit":1}),
    );
    assert_eq!(first["result"]["total"], 3);
    assert_eq!(first["result"]["rows"][0]["flowId"], 1);
    let id = first["result"]["snapshot"].as_u64().unwrap();
    let selected = query(
        &engine,
        json!({"filter":{"text":"PROC12","state":"active","proto":"udp"},"sort":{"key":"app","desc":false}}),
    );
    assert_eq!(selected["result"]["total"], 2);
    let subset = selected["result"]["snapshot"].as_u64().unwrap();
    let values = query(&engine, json!({"snapshot":id,"offset":1,"limit":2}));
    let before = values["result"]["rows"].as_array().unwrap();
    assert_eq!(before[0]["flowId"], 2);
    assert_eq!(before[1]["flowId"], 3);
    engine.advance(12_000_000);
    let after = query(&engine, json!({"snapshot":id,"offset":1,"limit":2}));
    for (old, new) in before
        .iter()
        .zip(after["result"]["rows"].as_array().unwrap())
    {
        let row: super::FlowRow = serde_json::from_value(new.clone()).unwrap();
        assert!(row.ended);
        assert_eq!(row.flow_id, old["flowId"]);
        assert_eq!(row.group_key, old["groupKey"]);
    }
    assert_eq!(
        query(&engine, json!({"snapshot":subset}))["result"]["total"],
        2
    );
    // A recently accessed snapshot survives a new page even when all four slots are occupied.
    let second = query(&engine, json!({}))["result"]["snapshot"]
        .as_u64()
        .unwrap();
    query(&engine, json!({}));
    query(&engine, json!({"snapshot":id}));
    query(&engine, json!({}));
    assert_eq!(query(&engine, json!({"snapshot":id}))["ok"], true);
    assert_eq!(
        query(&engine, json!({"snapshot":subset}))["error"]["code"],
        "not_found"
    );
    assert_eq!(query(&engine, json!({"snapshot":second}))["ok"], true);
    engine.advance(34_000_000);
    assert_eq!(
        query(&engine, json!({"snapshot":id}))["error"]["code"],
        "not_found"
    );
}

#[test]
fn capture_latency_uses_each_batchs_earliest_record_on_its_first_publication() {
    use ng_proto::{HelperMsg, PacketBatch};
    let mut engine = Engine::new();
    let feed = |e: &mut Engine, base, offsets: &[u32]| {
        let records = offsets
            .iter()
            .map(|offset| {
                let mut p =
                    packet(0, ("10.0.0.1:55555", "203.0.113.1:443"), 1, None, true, b"").record;
                p.ts_off_us = *offset;
                p
            })
            .collect();
        e.ingest_helper(HelperMsg::PacketBatch(PacketBatch {
            seq: 1,
            base_ts_us: base,
            records,
            procs: vec![],
        }));
    };
    let report = |e: &Engine| {
        serde_json::from_str::<serde_json::Value>(&e.query(r#"{"op":"diag.stats"}"#)).unwrap()["result"]["latency"]["packet_to_frame_ms"].clone()
    };
    engine.set_source("helper", "running");
    feed(&mut engine, 1_000_000, &[70_000, 20_000]);
    feed(&mut engine, 1_100_000, &[10_000]); // 90 ms; previous batch has 180 ms.
    feed(&mut engine, 999_999, &[]); // No contributing records.
    feed(&mut engine, 0, &[0]); // Unset capture timestamp.
    feed(&mut engine, 1_300_000, &[0]); // Capture time appears to be in the future.
    engine.record_frame_publication(1_200_000);
    engine.record_frame_publication(1_400_000);
    assert_eq!(
        report(&engine),
        serde_json::json!({"samples":2,"p50":90.0,"p95":180.0})
    );
    engine.set_source("pcap", "running");
    feed(&mut engine, 2_000_000, &[0]);
    engine.record_frame_publication(2_200_000);
    assert_eq!(
        report(&engine),
        serde_json::json!({"samples":0,"p50":null,"p95":null})
    );
}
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
    // More bytes and a fresh socket snapshot still describe the proxy process.
    // The paired application remains the owner displayed to the user.
    let logical_app = outer.app_id;
    let physical_pid = outer.pid;
    e.ingest(packet(
        at + 110_000,
        ("10.0.0.2:50201", "93.184.216.34:443"),
        physical_pid,
        Some(31),
        true,
        b"further bytes",
    ));
    e.update_sockets(vec![SocketEntry {
        pid: physical_pid,
        proto: 6,
        local: "10.0.0.2:50201".parse().unwrap(),
        remote: Some("93.184.216.34:443".parse().unwrap()),
        tcp_state: 4,
        so_handle: 6,
    }]);
    let outer = &e.flow_rows()[2];
    assert_eq!(
        (outer.app_id, outer.pid, outer.confidence),
        (logical_app, physical_pid, 60)
    );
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
        // Existing unnamed connections pick up a later DNS response on the next tick.
        e.ingest(packet(
            11_000_000,
            ("192.0.2.1:51501", "93.184.216.34:80"),
            3,
            Some(10),
            true,
            b"",
        ));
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
        e.advance(15_000_000);
        let existing = e.frame_rows().find(|r| r.remote_port == 80).unwrap();
        assert_eq!(existing.host.as_deref(), Some("fixture.example"));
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
