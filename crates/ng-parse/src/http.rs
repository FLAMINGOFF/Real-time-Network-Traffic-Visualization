use crate::{Parsed, hostname};

#[derive(Debug, PartialEq, Eq)]
pub struct HttpHost {
    pub host: String,
    pub proxy: bool,
}

fn authority(text: &str) -> Option<String> {
    let host = if let Some(ip) = text.strip_prefix('[') {
        let end = ip.find(']')?;
        let suffix = &ip[end + 1..];
        if !suffix.is_empty() {
            suffix.strip_prefix(':')?.parse::<u16>().ok()?;
        }
        &ip[..end]
    } else if let Some((name, port)) = text.rsplit_once(':') {
        port.parse::<u16>().ok()?;
        name
    } else {
        text
    };
    hostname(host.as_bytes())
}

pub fn http_host(data: &[u8]) -> Parsed<HttpHost> {
    let prefix = &data[..data.len().min(8192)];
    let Some(end) = prefix.windows(4).position(|v| v == b"\r\n\r\n") else {
        return if data.len() >= 8192 {
            Parsed::Invalid
        } else {
            Parsed::NeedMore
        };
    };
    let Ok(header) = std::str::from_utf8(&prefix[..end]) else {
        return Parsed::Invalid;
    };
    let mut lines = header.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some("HTTP/1.0" | "HTTP/1.1"), None) =
        (first.next(), first.next(), first.next(), first.next())
    else {
        return Parsed::Invalid;
    };
    if method.is_empty() || !method.bytes().all(|c| c.is_ascii_uppercase()) {
        return Parsed::Invalid;
    }
    let host = if method == "CONNECT" {
        authority(target)
    } else if let Some(absolute) = target
        .strip_prefix("http://")
        .or_else(|| target.strip_prefix("https://"))
    {
        authority(absolute.split(['/', '?', '#']).next().unwrap_or_default())
    } else {
        lines
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.eq_ignore_ascii_case("host"))
            .and_then(|(_, value)| authority(value.trim()))
    };
    host.map_or(Parsed::Invalid, |host| {
        Parsed::Done(HttpHost {
            host,
            proxy: method == "CONNECT",
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_only_first_request() {
        let bytes = b"GET / HTTP/1.1\r\nhOsT: EXAMPLE.TEST:80\r\nCookie: private\r\n\r\n";
        assert_eq!(
            http_host(bytes),
            Parsed::Done(HttpHost {
                host: "example.test".into(),
                proxy: false
            })
        );
        assert_eq!(http_host(b"GET /"), Parsed::NeedMore);
        assert_eq!(
            http_host(b"CONNECT [2001:db8::1]:443 HTTP/1.1\r\n\r\n"),
            Parsed::Done(HttpHost {
                host: "2001:db8::1".into(),
                proxy: true
            })
        );
    }
}
