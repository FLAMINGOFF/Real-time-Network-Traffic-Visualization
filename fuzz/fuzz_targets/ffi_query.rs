#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let mut engine = ng_engine::Engine::new();
        for reply in [engine.query(text), engine.command(text)] {
            let json =
                serde_json::from_str::<serde_json::Value>(&reply).expect("valid response envelope");
            assert!(json.is_object());
        }
    }
});
