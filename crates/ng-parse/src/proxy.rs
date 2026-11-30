use crate::{Parsed, hostname};
use std::net::{Ipv4Addr, Ipv6Addr};

/// Inspect a SOCKS4/4a or SOCKS5 CONNECT destination in a client's opening bytes.
pub fn proxy_host(data: &[u8]) -> Parsed<String> {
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
            return Parsed::Done(ip.to_string());
        }
        let name = &tail[end + 1..];
        let Some(end) = name.iter().position(|&v| v == 0) else {
            return if data.len() < 1024 {
                Parsed::NeedMore
            } else {
                Parsed::Invalid
            };
        };
        return hostname(&name[..end]).map_or(Parsed::Invalid, Parsed::Done);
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
    } else if data.get(3) == Some(&5) {
        request = &data[3..];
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
    addr.map_or(Parsed::Invalid, Parsed::Done)
}
