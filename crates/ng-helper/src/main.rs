#![deny(unsafe_code)]

use std::process::ExitCode;

#[cfg(target_os = "macos")]
mod server;
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod sys;

fn main() -> ExitCode {
    if std::env::args_os().skip(1).eq(["--version"]) {
        println!("netglobe-helper {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    #[cfg(target_os = "macos")]
    {
        match server::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("netglobe-helper: {}", error.kind());
                ExitCode::from(64)
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        eprintln!("netglobe-helper requires macOS");
        ExitCode::FAILURE
    }
}
