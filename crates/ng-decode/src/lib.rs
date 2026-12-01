#![forbid(unsafe_code)]

//! Decoding of packet-tap, link, network and transport headers.

mod apple_pcapng;
mod packet;
mod pcap;
mod pktap;
pub use apple_pcapng::*;
pub use packet::*;
pub use pcap::*;
pub use pktap::*;

fn get<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N], DecodeError> {
    data.get(at..)
        .and_then(|s| s.get(..N))
        .and_then(|s| s.try_into().ok())
        .ok_or(DecodeError::Truncated)
}
