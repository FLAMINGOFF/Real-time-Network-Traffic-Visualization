use ng_engine::{Engine, ReplayEvent, ReplaySource};
use serde_json::{Value, json};
use std::path::PathBuf;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/pcap/synthetic-terminal-http.pcap")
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
