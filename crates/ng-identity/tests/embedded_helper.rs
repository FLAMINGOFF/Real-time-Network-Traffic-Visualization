#![cfg(target_os = "macos")]

use ng_identity::is_monitor_process;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const INFO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>NetGlobe</string>
<key>CFBundleIdentifier</key><string>org.example.netglobe.fixture</string>
<key>CFBundleName</key><string>NetGlobe</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
</dict></plist>"#;

struct TemporaryDirectory(PathBuf);

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn checked(command: &mut Command) -> Vec<u8> {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?} returned {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    output.stdout
}

fn check_running_helper(executable: &Path, expected: bool) {
    let mut child = Command::new(executable)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // The unprivileged fixture must execute and echo our marker before
    // its live PID can be tested. Closing stdin ends just this child.
    let mut input = child.stdin.take().unwrap();
    input.write_all(b"ready\n").unwrap();
    let mut reply = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut reply)
        .unwrap();
    assert_eq!(reply, "ready\n");
    let matches = is_monitor_process(child.id() as i32, executable.to_str().unwrap());
    drop(input);
    assert!(child.wait().unwrap().success());
    assert_eq!(matches, expected);
}

#[test]
fn signed_application_recognizes_only_its_embedded_helper() {
    let executable = std::env::current_exe().unwrap();
    if executable.ends_with("Contents/MacOS/NetGlobe") {
        let embedded = executable.with_file_name("netglobe-helper");
        let outside = executable
            .ancestors()
            .nth(4)
            .unwrap()
            .join("netglobe-helper");
        check_running_helper(&embedded, true);
        check_running_helper(&outside, false);
        return;
    }

    let path = checked(
        Command::new("/usr/bin/mktemp")
            .arg("-d")
            .arg(std::env::temp_dir().join("ng-identity-bundle.XXXXXXXX")),
    );
    let temp = TemporaryDirectory(PathBuf::from(String::from_utf8(path).unwrap().trim_end()));
    let app = temp.0.join("NetGlobe.app");
    let binaries = app.join("Contents/MacOS");
    fs::create_dir_all(&binaries).unwrap();
    let monitor = binaries.join("NetGlobe");
    let helper = binaries.join("netglobe-helper");
    fs::copy(executable, &monitor).unwrap();
    // Build our own ordinary Mach-O. Copies of Apple platform executables
    // may retain launch restrictions when re-signed on older macOS releases.
    checked(
        Command::new("/usr/bin/clang")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/echo-helper.c"))
            .arg("-o")
            .arg(&helper),
    );
    fs::write(app.join("Contents/Info.plist"), INFO).unwrap();
    checked(
        Command::new("/usr/bin/codesign")
            .args([
                "--force",
                "--sign",
                "-",
                "--identifier",
                "org.example.netglobe.fixture.helper",
            ])
            .arg(&helper),
    );
    checked(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-"])
            .arg(&app),
    );
    // The external process runs an identical signed binary with the same basename.
    fs::copy(&helper, temp.0.join("netglobe-helper")).unwrap();
    checked(Command::new(monitor).args([
        "--exact",
        "signed_application_recognizes_only_its_embedded_helper",
        "--nocapture",
    ]));
}
