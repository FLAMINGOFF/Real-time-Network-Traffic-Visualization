use ng_engine::Engine;
use serde_json::{Value, json};

#[test]
fn acknowledges_a_single_alert_and_coalesces_repeated_changes() {
    let mut engine = Engine::demo();
    engine.enable_alert_events();
    engine.demo_tick(2_000_000);
    let rows: Value = serde_json::from_str(&engine.query(r#"{"op":"alerts.list"}"#)).unwrap();
    let id = rows["result"]["rows"][0]["alertId"].as_u64().unwrap();
    engine.take_alert_events();
    for _ in 0..2 {
        let reply: Value = serde_json::from_str(
            &engine.command(
                &json!({
                    "op":"alerts.ack", "args":{"ids":[id]}
                })
                .to_string(),
            ),
        )
        .unwrap();
        assert_eq!(reply["ok"], true);
    }
    let events = engine.take_alert_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, "alert.updated");
    assert_eq!(events[0].1["alertId"], id);
    assert_eq!(events[0].1["status"], "acknowledged");
    assert!(engine.take_alert_events().is_empty());
}
