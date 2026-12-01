#![deny(unsafe_code)]

//! macOS packet capture and network interface discovery.

mod window;
pub use window::PacketProcessor;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod sys;
#[cfg(target_os = "macos")]
pub use sys::{LiveCapture, interfaces};

/// Name-based fallback when only the packet-tap interface name is available.
pub fn interface_kind(name: &str) -> ng_proto::IfaceKind {
    use ng_proto::IfaceKind;
    if name.starts_with("lo") {
        IfaceKind::Loopback
    } else if name.starts_with("utun") || name.starts_with("ipsec") || name.starts_with("ppp") {
        IfaceKind::Tunnel
    } else if name.starts_with("bridge") {
        IfaceKind::Bridge
    } else if name.starts_with("en") {
        IfaceKind::Ethernet
    } else {
        IfaceKind::Other
    }
}
