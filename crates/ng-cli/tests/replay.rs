use std::process::Command;

#[test]
fn replay_accepts_json_before_and_after_the_capture() {
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/pcap/synthetic-terminal-http.pcap"
    );
    let run = |args: [&str; 2]| {
        let result = Command::new(env!("CARGO_BIN_EXE_netglobe"))
            .arg("replay")
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    };
    let output = run(["--json", fixture]);
    assert_eq!(output, run([fixture, "--json"]));
    assert!(!output.trim().is_empty());
    for line in output.lines() {
        assert!(
            serde_json::from_str::<serde_json::Value>(line)
                .unwrap()
                .is_object()
        );
    }
}
