#![deny(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args_os().skip(1).eq(["--version"]) {
        println!("netglobe-helper {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    eprintln!("netglobe-helper: capture is unavailable in this bootstrap build");
    ExitCode::FAILURE
}
