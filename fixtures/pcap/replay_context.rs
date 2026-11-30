// Shared only by test targets. Application replay never reads a trust rule or
// user-idle state from the capture file or process metadata.
pub fn prepare(engine: &mut ng_engine::Engine, capture: &std::path::Path) {
    if capture.file_name().and_then(|s| s.to_str()) != Some("synthetic-rules-synthetic.pcap") {
        return;
    }
    let folder = capture.parent().unwrap();
    let geo = folder.parent().unwrap().join("geo");
    engine
        .load_geo(&geo, Some(&geo.join("GeoIP2-Country-Test.mmdb")))
        .unwrap();
    engine
        .replay_file(&folder.join("synthetic-rules-synthetic.seed.pcap"))
        .unwrap();
    let agent = engine.flow_rows()[0].app_id;
    let command = serde_json::json!({"op":"trust.add","args":{"scope":"appSignal","appId":agent,"signal":"NO_SNI"}});
    let response: serde_json::Value =
        serde_json::from_str(&engine.command(&command.to_string())).unwrap();
    assert_eq!(response["ok"], true);
    engine.command(r#"{"op":"ui.user_idle","args":{"idleS":360}}"#);
    engine.advance(8 * 86_400_000_000 - 1);
}
