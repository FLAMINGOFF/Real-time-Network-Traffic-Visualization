use crate::{Parsed, hostname};
use std::net::{Ipv4Addr, Ipv6Addr};

/// Inspect a SOCKS4/4a or SOCKS5 CONNECT destination in a client's opening bytes.
pub fn proxy_host(data: &[u8]) -> Parsed<String> {
    match proxy_target(data) {
        Parsed::Done((h, _)) => Parsed::Done(h),
        Parsed::Invalid => Parsed::Invalid,
        Parsed::NeedMore => Parsed::NeedMore,
    }
}
pub fn proxy_target(data: &[u8]) -> Parsed<(String, u16)> {
    let Some(&v) = data.first() else {
        return Parsed::NeedMore;
    };
    if v == 4 {
        if data.len() < 8 {
            return Parsed::NeedMore;
        }
        if data[1] != 1 {
            return Parsed::Invalid;
        }
        let port = u16::from_be_bytes([data[2], data[3]]);
        let ip = Ipv4Addr::new(data[4], data[5], data[6], data[7]);
        let tail = &data[8..data.len().min(1024)];
        let Some(end) = tail.iter().position(|&v| v == 0) else {
            return if data.len() < 1024 {
                Parsed::NeedMore
            } else {
                Parsed::Invalid
            };
        };
        if data[4..7] != [0, 0, 0] || data[7] == 0 {
            return Parsed::Done((ip.to_string(), port));
        }
        let name = &tail[end + 1..];
        let Some(end) = name.iter().position(|&v| v == 0) else {
            return if data.len() < 1024 {
                Parsed::NeedMore
            } else {
                Parsed::Invalid
            };
        };
        return hostname(&name[..end]).map_or(Parsed::Invalid, |h| Parsed::Done((h, port)));
    }
    if v != 5 {
        return Parsed::Invalid;
    }
    if data.len() < 4 {
        return Parsed::NeedMore;
    }
    let mut request = data;
    if data[1] != 1 || data[2] != 0 || !matches!(data[3], 1 | 3 | 4) {
        let offset = 2 + usize::from(data[1]);
        let Some(bytes) = data.get(offset..) else {
            return Parsed::NeedMore;
        };
        request = bytes;
    }
    if request.first() == Some(&1) {
        let Some(&user_len) = request.get(1) else {
            return Parsed::NeedMore;
        };
        let pass_at = 2 + usize::from(user_len);
        let Some(&pass_len) = request.get(pass_at) else {
            return Parsed::NeedMore;
        };
        let Some(rest) = request.get(pass_at + 1 + usize::from(pass_len)..) else {
            return Parsed::NeedMore;
        };
        request = rest;
    }
    if request.len() < 4 {
        return Parsed::NeedMore;
    }
    if request[..3] != [5, 1, 0] {
        return Parsed::Invalid;
    }
    let addr = match request[3] {
        1 if request.len() >= 10 => {
            Some(Ipv4Addr::new(request[4], request[5], request[6], request[7]).to_string())
        }
        4 if request.len() >= 22 => {
            Some(Ipv6Addr::from(<[u8; 16]>::try_from(&request[4..20]).unwrap()).to_string())
        }
        3 if request.len() >= 5 => {
            let n = usize::from(request[4]);
            if request.len() < 7 + n {
                return Parsed::NeedMore;
            }
            hostname(&request[5..5 + n])
        }
        1 | 3 | 4 => return Parsed::NeedMore,
        _ => None,
    };
    let port_at = match request[3] {
        1 => 8,
        4 => 20,
        3 if request.len() >= 5 => 5 + usize::from(request[4]),
        _ => return Parsed::Invalid,
    };
    let Some(port) = request.get(port_at..port_at + 2) else {
        return Parsed::NeedMore;
    };
    addr.map_or(Parsed::Invalid, |h| {
        Parsed::Done((h, u16::from_be_bytes([port[0], port[1]])))
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skips_complete_auth_subnegotiation_before_socks5_domain_and_port() {
        let mut data = vec![
            5, 1, 2, 1, 3, b'a', b'b', b'c', 2, b'p', b'w', 5, 1, 0, 3, 7,
        ];
        data.extend_from_slice(b"one.dev");
        data.extend_from_slice(&443_u16.to_be_bytes());
        assert_eq!(proxy_target(&data), Parsed::Done(("one.dev".into(), 443)));
        assert_eq!(proxy_target(&data[..8]), Parsed::NeedMore);
        let request = [4, 1, 0, 80, 0, 0, 0, 1, 0, b'e', b'.', b'x', 0];
        assert_eq!(proxy_target(&request), Parsed::Done(("e.x".into(), 80)));
    }
}
