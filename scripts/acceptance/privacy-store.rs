use ng_engine::Engine;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{env, fs, path::Path};

fn result(response: String) -> Value {
    let value: Value = serde_json::from_str(&response).unwrap();
    assert_eq!(value["ok"], true, "{value}");
    value["result"].clone()
}

fn query(engine: &Engine, operation: &str) -> Value {
    result(engine.query(&json!({"op": operation}).to_string()))
}

fn command(engine: &mut Engine, operation: &str, args: Value) {
    result(engine.command(&json!({"op": operation, "args": args}).to_string()));
}

fn table_counts(db: &Connection) -> Value {
    let mut counts = json!({});
    for table in [
        "flows",
        "minute_stats",
        "apps",
        "alerts",
        "trust_rules",
        "baseline",
        "identity_cache",
        "tracker_lists",
    ] {
        counts[table] = db
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                r.get::<_, u32>(0)
            })
            .unwrap()
            .into();
    }
    counts["nonSchemaMetadata"] = db
        .query_row(
            "SELECT count(*) FROM meta WHERE key != 'schema_version'",
            [],
            |r| r.get::<_, u32>(0),
        )
        .unwrap()
        .into();
    counts
}

fn main() {
    let args: Vec<_> = env::args().collect();
    let work = Path::new(&args[1]);
    let store = work.join("store");
    fs::create_dir(&store).expect("store must be new");
    let path = Path::new(&args[2]);
    let mut engine = Engine::new();
    engine.open_store(&store).unwrap();
    engine.replay_file(path).unwrap();
    let live = query(&engine, "diag.stats");
    assert!(live["packets"].as_u64().unwrap() > 0);
    fs::write(work.join("stats.json"), serde_json::to_vec(&live).unwrap()).unwrap();
    fs::write(
        work.join("settings.json"),
        serde_json::to_vec(&query(&engine, "settings.get")).unwrap(),
    )
    .unwrap();
    engine.advance(701_000_000);
    let db = Connection::open(store.join("netglobe.sqlite")).unwrap();
    let history = query(&engine, "history.flows");
    assert_eq!(history["rows"][0]["host"], "fixture.example");
    assert_eq!(history["rows"][0]["remoteIp"], "203.0.113.9");
    let before = table_counts(&db);
    assert!(before["flows"].as_u64().unwrap() > 0 && before["minute_stats"].as_u64().unwrap() > 0);
    command(
        &mut engine,
        "settings.set",
        json!({"patch":{"retentionDays":0}}),
    );
    let immediately = table_counts(&db);
    assert_eq!(immediately["flows"], 0);
    assert_eq!(immediately["minute_stats"], 0);
    drop(engine);
    let mut engine = Engine::new();
    engine.open_store(&store).unwrap();
    let after_restart = query(&engine, "settings.get")["retentionDays"].clone();
    assert_eq!(after_restart, 0);
    engine.replay_file(path).unwrap();
    let received = query(&engine, "diag.stats")["packets"].as_u64().unwrap();
    assert!(received > 0);
    engine.advance(701_000_000);
    let disabled = table_counts(&db);
    assert_eq!(disabled["flows"], 0);
    assert_eq!(disabled["minute_stats"], 0);
    // Start a fresh engine clock so the same supplied packet timestamps can be replayed again.
    drop(engine);
    let mut engine = Engine::new();
    engine.open_store(&store).unwrap();
    command(
        &mut engine,
        "settings.set",
        json!({"patch":{"retentionDays":7}}),
    );
    engine.replay_file(path).unwrap();
    engine.advance(701_000_000);
    command(
        &mut engine,
        "trust.add",
        json!({"scope":"trackerAllow","registrable":"fixture.example"}),
    );
    // Some tables only populate with a helper, OS identities or a learned fleet. Positive-control
    // rows seed those same SQLite tables directly inside this throwaway store before the real clear.
    db.execute_batch("INSERT OR IGNORE INTO alerts VALUES(900001,'canary',0,0,0,'[]',NULL,'fixture.example',NULL,NULL,0,0,1,0,NULL);
        INSERT OR IGNORE INTO trust_rules VALUES(900001,0,NULL,NULL,'fixture.example',NULL,NULL,NULL,0,'synthetic');
        INSERT OR IGNORE INTO baseline VALUES(900001,0,'fixture.example',0,0,1,1);
        INSERT OR IGNORE INTO identity_cache VALUES('privacy-test',0,0,0,0,'{}',0);
        INSERT OR IGNORE INTO tracker_lists VALUES(900001,0,'fixture.example',1,NULL,NULL,0,1);").unwrap();
    let populated = table_counts(&db);
    assert!(
        populated
            .as_object()
            .unwrap()
            .values()
            .all(|x| x.as_u64().unwrap() > 0),
        "{populated}"
    );
    command(&mut engine, "data.clear_all", json!({}));
    let cleared = table_counts(&db);
    assert!(
        cleared
            .as_object()
            .unwrap()
            .values()
            .all(|x| x.as_u64() == Some(0)),
        "{cleared}"
    );
    assert_eq!(query(&engine, "trust.list"), json!([]));
    drop(db);
    drop(engine);
    let mut engine = Engine::new();
    engine.open_store(&store).unwrap();
    let db = Connection::open(store.join("netglobe.sqlite")).unwrap();
    let reopened = table_counts(&db);
    assert_eq!(cleared, reopened);
    assert_eq!(query(&engine, "history.flows")["total"], 0);
    assert_eq!(query(&engine, "trust.list"), json!([]));
    let report = json!({"beforeRetentionZero":before,"immediatelyAfterRetentionZero":immediately,
        "retentionDaysAfterRestart":after_restart,"packetsReplayedAtZeroDays":received,"afterReplayAtZeroDays":disabled,
        "beforeClear":populated,"immediatelyAfterClear":cleared,"afterReopenFollowingClear":reopened,
        "positiveControls":{"fixtureHostnameInHistory":true,"fixtureRemoteIPv4InHistory":true,"enginePacketsBeforeExport":live["packets"],"tablesSeededDirectly":["alerts","trust_rules","baseline","identity_cache","tracker_lists"]}});
    fs::write(
        work.join("store-evidence.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
}
