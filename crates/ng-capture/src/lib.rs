#![deny(unsafe_code)]

//! macOS packet capture and network interface discovery.

mod window;
pub use window::PacketProcessor;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod sys;
#[cfg(target_os = "macos")]
pub use sys::{LiveCapture, interfaces};
