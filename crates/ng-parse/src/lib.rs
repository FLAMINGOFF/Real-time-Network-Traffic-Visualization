//! Bounded, passive decoders for the first bytes of an observed connection.
#![forbid(unsafe_code)]

mod dns;
mod http;
mod proxy;
mod quic;
pub use proxy::{proxy_host, proxy_target};
mod tls;

pub use dns::{DnsMessage, dns_message};
pub use http::{HttpHost, http_host};
pub use quic::QuicInitial;
pub use tls::{TlsInfo, client_hello};

pub const MAX_HANDSHAKE: usize = 16 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Parsed<T> {
    NeedMore,
    Done(T),
    Invalid,
}

pub(crate) fn hostname(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?.trim_end_matches('.');
    if text.is_empty() || text.len() > 253 {
        return None;
    }
    if text.parse::<std::net::IpAddr>().is_ok() {
        return Some(text.to_ascii_lowercase());
    }
    text.split('.')
        .all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
        .then(|| text.to_ascii_lowercase())
}

#[derive(Default, Debug)]
pub struct Reassembly {
    base: Option<u32>,
    prefix: Vec<u8>,
    pending: Vec<(usize, Vec<u8>)>,
}

impl Reassembly {
    pub fn starting_at(sequence: u32) -> Self {
        Self {
            base: Some(sequence),
            ..Self::default()
        }
    }

    /// First observations win on overlaps. Refuse windows beyond the handshake budget.
    pub fn push(&mut self, sequence: u32, bytes: &[u8]) -> Option<&[u8]> {
        let base = *self.base.get_or_insert(sequence);
        let relative = sequence.wrapping_sub(base) as i32;
        let skip = if relative < 0 {
            (relative.unsigned_abs() as usize).min(bytes.len())
        } else {
            0
        };
        let start = relative.max(0) as usize;
        if start >= MAX_HANDSHAKE {
            return None;
        }
        let bytes = &bytes[skip..];
        let end = start + bytes.len().min(MAX_HANDSHAKE - start);
        // Preserve older out-of-order bytes when a later segment fills the gap.
        let mut cursor = start.max(self.prefix.len());
        let mut additions = Vec::new();
        for (offset, saved) in &self.pending {
            if cursor >= end {
                break;
            }
            if cursor < *offset {
                let stop = end.min(*offset);
                additions.push((cursor, bytes[cursor - start..stop - start].to_vec()));
            }
            cursor = cursor.max(offset + saved.len());
        }
        if cursor < end {
            additions.push((cursor, bytes[cursor - start..end - start].to_vec()));
        }
        self.pending.extend(additions);
        self.pending.sort_by_key(|(pos, _)| *pos);
        while self
            .pending
            .first()
            .is_some_and(|(pos, _)| *pos == self.prefix.len())
        {
            self.prefix.extend(self.pending.remove(0).1);
        }
        (self.pending.len() <= 8).then_some(&self.prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reordered_and_overlapping_bytes_are_stable_across_wrap() {
        let mut window = Reassembly::starting_at(u32::MAX - 2);
        assert_eq!(window.push(0, b"def"), Some(&b""[..]));
        assert_eq!(window.push(u32::MAX - 2, b"abcXX"), Some(&b"abcdef"[..]));
        assert_eq!(window.push(u32::MAX - 2, b"qqq"), Some(&b"abcdef"[..]));
    }
}
