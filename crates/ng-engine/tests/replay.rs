use ng_engine::{Engine, ReplayEvent, ReplaySource};
use serde_json::{Value, json};
use std::path::PathBuf;
#[path = "../../../fixtures/pcap/replay_context.rs"]
mod replay_context;

#[test]
fn historical_rows_retain_path_and_expire_while_idle() {
    const DAY: u64 = 86_400_000_000;
    let dir = std::env::temp_dir().join(format!("ng-history-idle-{}", std::process::id()));
    let mut engine = Engine::new();
    engine.open_store(&dir).unwrap();
    engine.command(r#"{"op":"data.clear_all"}"#);
    engine.command(
        r#"{"op":"settings.set","args":{"patch":{"recordHostnames":false,"retentionDays":1}}}"#,
    );
    engine.replay_file(&fixture()).unwrap();
    engine.advance(701_000_000);
    let out = query(&engine, "history.flows", json!({}));
    let row = &out["rows"][0];
    assert_eq!(row["host"], Value::Null);
    assert_eq!(row["registrable"], "fixture.example");
    assert_eq!(row["path"], "direct");
    assert_eq!(row["iface"], "en0");
    assert_eq!(row["initiatedLocally"], true);
    assert_eq!(row["nameSource"], "httpHost");
    assert_eq!(
        query(&engine, "history.minutes", json!({"groupBy":"country"}))[0]["bytesUp"],
        161
    );
    engine.advance(DAY + 3_700_000_000);
    assert_eq!(query(&engine, "history.flows", json!({}))["total"], 0);
    assert!(
        query(&engine, "history.minutes", json!({}))
            .as_array()
            .unwrap()
            .is_empty()
    );
    drop(engine);
    std::fs::remove_file(dir.join("netglobe.sqlite")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn history_query_covers_seven_full_days_and_rejects_invalid_ranges() {
    let dir = std::env::temp_dir().join(format!("ng-history-range-{}", std::process::id()));
    let mut engine = Engine::new();
    engine.open_store(&dir).unwrap();
    engine.command(r#"{"op":"data.clear_all"}"#);
    let db = rusqlite::Connection::open(dir.join("netglobe.sqlite")).unwrap();
    db.execute_batch("WITH RECURSIVE m(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM m WHERE i+1<10080) INSERT INTO minute_stats SELECT i,1,'GB',1,2,1 FROM m;").unwrap();
    for group in ["app", "country"] {
        let result = query(
            &engine,
            "history.minutes",
            json!({"fromUs":0,"toUs":10080u64*60_000_000-1,"groupBy":group}),
        );
        let rows = result.as_array().unwrap();
        assert_eq!(rows.len(), 10080);
        assert_eq!(rows[10079]["minute"], 10079);
    }
    for (op, args) in [
        ("history.minutes", json!({"fromUs":7,"toUs":3})),
        ("history.minutes", json!({"groupBy":"city"})),
        ("history.flows", json!({"fromUs":"100"})),
    ] {
        let response: Value =
            serde_json::from_str(&engine.query(&json!({"op":op,"args":args}).to_string())).unwrap();
        assert_eq!(response["error"]["code"], "bad_request");
    }
    drop(db);
    drop(engine);
    std::fs::remove_file(dir.join("netglobe.sqlite")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn newer_database_opens_read_only_even_with_an_unknown_schema() {
    let dir = std::env::temp_dir().join(format!("ng-history-future-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("netglobe.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT); INSERT INTO meta VALUES('schema_version','2'); CREATE TABLE newer(data TEXT); INSERT INTO newer VALUES('untouched');").unwrap();
    drop(db);
    let mut engine = Engine::new();
    engine.open_store(&dir).unwrap();
    assert_eq!(query(&engine, "status.get", json!({}))["readOnly"], true);
    let response: Value = serde_json::from_str(
        &engine.command(r#"{"op":"settings.set","args":{"patch":{"retentionDays":0}}}"#),
    )
    .unwrap();
    assert_eq!(response["error"]["code"], "read_only");
    drop(engine);
    let db = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(
        db.query_row("SELECT data FROM newer", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "untouched"
    );
    drop(db);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/pcap/synthetic-terminal-http.pcap")
}

#[test]
fn pktap_scenarios_match_documented_attribution_and_paths() {
    for stem in [
        "safari-browse",
        "chrome-quic",
        "background-update",
        "vpn-utun",
        "local-proxy",
        "vm-nat",
        "ipv6-fragments",
        "ech-and-pq",
        "rules-synthetic",
    ] {
        let capture = fixture().with_file_name(format!("synthetic-{stem}.pcap"));
        let expected: Vec<Value> = serde_json::from_slice(
            &std::fs::read(capture.with_extension("attribution.json")).unwrap(),
        )
        .unwrap();
        let mut e = Engine::new();
        replay_context::prepare(&mut e, &capture);
        e.replay_file(&capture).unwrap();
        let actual = e.flow_rows();
        assert_eq!(
            actual.len(),
            expected.len(),
            "{stem}: {:?}",
            actual.iter().map(|r| r.local_port).collect::<Vec<_>>()
        );
        for truth in &expected {
            let row = actual
                .iter()
                .find(|r| u64::from(r.local_port) == truth["localPort"].as_u64().unwrap())
                .unwrap();
            let row = serde_json::to_value(row).unwrap();
            for (field, value) in truth.as_object().unwrap() {
                assert_eq!(
                    &row[field], value,
                    "{stem} / {} / {field}",
                    truth["localPort"]
                );
            }
        }
        let mut second = Engine::new();
        replay_context::prepare(&mut second, &capture);
        second.replay_file(&capture).unwrap();
        assert_eq!(
            serde_json::to_value(&actual).unwrap(),
            serde_json::to_value(second.flow_rows()).unwrap()
        );
        if stem == "vm-nat" {
            let status = query(&e, "status.get", json!({}));
            assert_eq!(status["bytesUp"], 83);
            assert_eq!(status["natCopyBytes"], 83);
            assert_eq!(actual.iter().map(|r| r.bytes_up).sum::<u64>(), 166);
            assert_eq!(e.render_rows().count(), 1);
        }
        if stem == "rules-synthetic" {
            let all: std::collections::BTreeSet<_> = actual
                .iter()
                .flat_map(|r| r.reasons.iter().map(String::as_str))
                .collect();
            let expected = [
                "NEW_APP",
                "UNUSUAL_COUNTRY",
                "DIRECT_IP",
                "NONSTANDARD_PORT",
                "EXEC_FROM_TEMP",
                "BACKGROUND_UPLOAD",
                "INVALID_SIGNATURE",
                "UNSIGNED",
                "ADHOC_SIGNED",
                "SIGNER_CHANGED",
                "NO_SNI",
                "SNI_IP_LITERAL",
                "BACKGROUND_PROCESS",
                "HIGH_UPLOAD_RATIO",
                "TRACKER_DOMAIN",
            ]
            .into_iter()
            .collect();
            assert_eq!(all, expected);
        }
    }
}

#[test]
fn physical_nat_record_may_precede_the_bridge_observation() {
    let mut src = ReplaySource::open(&fixture().with_file_name("synthetic-vm-nat.pcap")).unwrap();
    let mut engine = Engine::new();
    src.configure(&mut engine);
    let mut packets = Vec::new();
    while let ReplayEvent::Packet(p) = src.next_event().unwrap() {
        packets.push(p);
    }
    for pair in packets.chunks_exact_mut(2) {
        pair.swap(0, 1);
        let ts = pair[0].ts_us;
        pair[0].ts_us = pair[1].ts_us;
        pair[1].ts_us = ts;
    }
    for p in packets {
        engine.ingest(p);
    }
    engine.advance(engine.now_us() + 3_000_000);
    let status = query(&engine, "status.get", json!({}));
    assert_eq!(status["bytesUp"], 83);
    assert_eq!(status["natCopyBytes"], 83);
    assert_eq!(engine.render_rows().count(), 1);
}

#[test]
fn stress_profile_has_five_thousand_distinct_routes() {
    let mut e = Engine::new();
    e.demo_tick_profile(1_000_000, "stress-5k");
    let count = |e: &Engine| {
        use std::collections::HashSet;
        let mut apps = HashSet::new();
        let mut nodes = HashSet::new();
        let mut arcs = HashSet::new();
        let mut n = 0;
        for row in e.render_rows() {
            apps.insert(row.app_id);
            nodes.insert(row.remote_ip);
            arcs.insert((row.app_id, row.remote_ip));
            n += 1;
        }
        (n, apps.len(), nodes.len(), arcs.len())
    };
    assert_eq!(count(&e), (100000, 1000, 2000, 5000));
    let id = e.render_rows().next().unwrap().flow_id;
    e.demo_tick_profile(1_100_000, "stress-5k");
    assert_eq!(count(&e), (100000, 1000, 2000, 5000));
    assert_eq!(e.render_rows().next().unwrap().flow_id, id);
}
fn query(engine: &Engine, op: &str, args: Value) -> Value {
    let v: Value =
        serde_json::from_str(&engine.query(&json!({"op":op,"args":args}).to_string())).unwrap();
    assert_eq!(v["ok"], true, "{v}");
    v["result"].clone()
}

#[test]
fn deterministic_replay_attributes_curl_and_reassembles_http() {
    let run = || {
        let mut e = Engine::new();
        e.replay_file(&fixture()).unwrap();
        e
    };
    let e = run();
    let rows = e.flow_rows();
    assert_eq!(rows.len(), 1);
    let r = &rows[0];
    assert_eq!(
        r.bytes_up,
        120 + b"GET / HTTP/1.1\r\nHost: fixture.example\r\n\r\n".len() as u64
    );
    assert_eq!((r.bytes_down, r.pkts_up, r.pkts_down), (80, 3, 2));
    assert_eq!(r.rtt_us, Some(20000));
    assert_eq!(r.host.as_deref(), Some("fixture.example"));
    assert_eq!(r.group_key, "path:/usr/bin/curl");
    assert_eq!(r.launched_by.as_deref(), Some("Terminal"));
    assert_eq!(r.confidence, 95);
    assert!(r.lat.is_none());
    assert_eq!(
        query(&e, "flows.list", json!({})),
        query(&run(), "flows.list", json!({}))
    );
    let mut source = ReplaySource::open(&fixture()).unwrap();
    let mut streaming = Engine::new();
    source.configure(&mut streaming);
    while let ReplayEvent::Packet(packet) = source.next_event().unwrap() {
        streaming.ingest(packet);
    }
    streaming.advance(streaming.now_us());
    assert_eq!(
        serde_json::to_value(rows).unwrap(),
        serde_json::to_value(streaming.flow_rows()).unwrap()
    );
}

#[test]
fn demo_queries_trust_and_view_filters() {
    let mut e = Engine::demo();
    e.demo_tick(1_500_000);
    let page = query(
        &e,
        "flows.list",
        json!({"filter":{"text":"tokyo"},"limit":5}),
    );
    assert_eq!(page["total"], 0);
    let a = query(&e, "alerts.list", json!({}));
    assert!(
        a["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["category"] == "privacy")
    );
    let app = e.flow_rows()[0].app_id;
    e.command(&json!({"op":"apps.set_hidden","args":{"appId":app,"hidden":true}}).to_string());
    assert!(e.render_rows().all(|r| r.app_id != app));
    let response=e.command(r#"{"op":"trust.add","args":{"scope":"trackerAllow","registrable":"google-analytics.com"}}"#);
    assert_eq!(
        serde_json::from_str::<Value>(&response).unwrap()["ok"],
        true
    );
    assert!(e.flow_rows().iter().all(|r| r.privacy_score == 0));
}
#[test]
fn timeouts_release_flow_and_retention_zero_suppresses_history() {
    let dir = std::env::temp_dir().join(format!("ng-engine-store-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    {
        let mut e = Engine::new();
        e.open_store(&dir).unwrap();
        e.command(r#"{"op":"data.clear_all"}"#);
        e.replay_file(&fixture()).unwrap();
        e.advance(701_000_000);
        assert!(e.flow_rows().is_empty());
        assert!(
            !query(&e, "history.minutes", json!({}))
                .as_array()
                .unwrap()
                .is_empty()
        );
        let historic = query(&e, "history.flows", json!({"filter":{"appId":1}}));
        assert_eq!(historic["total"], 1);
        assert_eq!(historic["rows"][0]["bytesUp"], 161);
        assert_eq!(historic["rows"][0]["ended"], true);
        let export = dir.join("export.json");
        let exported = query(
            &e,
            "export.flows",
            json!({"format":"json","scope":"history","path":export}),
        );
        assert_eq!(exported["rows"], 1);
        let saved: Value = serde_json::from_slice(&std::fs::read(&export).unwrap()).unwrap();
        assert_eq!(saved[0]["host"], "fixture.example");
        std::fs::remove_file(export).unwrap();
        e.command(r#"{"op":"settings.set","args":{"patch":{"retentionDays":0}}}"#);
        assert_eq!(query(&e, "history.flows", json!({}))["total"], 0);
        e.command(r#"{"op":"data.clear_all"}"#);
        e.command(r#"{"op":"settings.set","args":{"patch":{"retentionDays":0}}}"#);
        e.replay_file(&fixture()).unwrap();
        e.advance(701_000_000);
        assert!(
            query(&e, "history.minutes", json!({}))
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    let mut e = Engine::new();
    e.open_store(&dir).unwrap();
    assert_eq!(query(&e, "settings.get", json!({}))["retentionDays"], 0);
    drop(e);
    std::fs::remove_file(dir.join("netglobe.sqlite")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
#[test]
fn appearance_survives_reopening_and_can_restore_default_color() {
    let dir = std::env::temp_dir().join(format!("ng-app-pref-{}", std::process::id()));
    let mut e = Engine::new();
    e.open_store(&dir).unwrap();
    e.replay_file(&fixture()).unwrap();
    let id = e.flow_rows()[0].app_id;
    assert_eq!(
        serde_json::from_str::<Value>(&e.command(
            &json!({"op":"apps.set_color","args":{"appId":id,"rgb":"#03B0CE"}}).to_string()
        ))
        .unwrap()["ok"],
        true
    );
    e.command(&json!({"op":"apps.set_hidden","args":{"appId":id,"hidden":true}}).to_string());
    drop(e);
    let mut e = Engine::new();
    e.open_store(&dir).unwrap();
    e.replay_file(&fixture()).unwrap();
    assert_eq!(e.app_color(id), Some(0x03b0ce));
    let app = query(&e, "apps.get", json!({"appId":id}));
    assert_eq!(app["hidden"], true);
    assert_eq!(app["colorOverride"], "#03B0CE");
    e.command(&json!({"op":"apps.set_color","args":{"appId":id,"rgb":null}}).to_string());
    assert_eq!(e.app_color(id), None);
    drop(e);
    std::fs::remove_file(dir.join("netglobe.sqlite")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
