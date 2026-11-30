#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        // These operations resolve user-selected filesystem paths in the real
        // app. Exercise their argument errors without touching the host.
        let safe;
        let text = if let Some(op) = serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|v| v["op"].as_str().map(str::to_owned))
            .filter(|op| {
                matches!(
                    op.as_str(),
                    "export.flows"
                        | "trackers.import"
                        | "geo.install_archive"
                        | "geo.import_mmdb"
                        | "ui.running_apps"
                )
            }) {
            safe = serde_json::json!({"op":op,"args":{}}).to_string();
            &safe
        } else {
            text
        };
        let mut engine = ng_engine::Engine::new();
        for reply in [engine.query(text), engine.command(text)] {
            let json =
                serde_json::from_str::<serde_json::Value>(&reply).expect("valid response envelope");
            assert!(json.is_object());
        }
    }
});
