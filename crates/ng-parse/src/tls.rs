use crate::{MAX_HANDSHAKE, Parsed, hostname};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TlsInfo {
    pub sni: Option<String>,
    pub ech: bool,
    pub pq_kex: bool,
    pub alpn: Vec<String>,
}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (first, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(first)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.take(2)?.try_into().ok()?))
    }
    fn bytes16(&mut self) -> Option<&'a [u8]> {
        let n = self.u16()?;
        self.take(n as usize)
    }
    fn bytes8(&mut self) -> Option<&'a [u8]> {
        let n = self.take(1)?[0];
        self.take(n as usize)
    }
}

pub(crate) fn hello(data: &[u8]) -> Option<TlsInfo> {
    let mut c = Cursor(data);
    c.take(34)?;
    if c.bytes8()?.len() > 32 {
        return None;
    }
    let suites = c.bytes16()?;
    if suites.is_empty() || !suites.len().is_multiple_of(2) || c.bytes8()?.is_empty() {
        return None;
    }
    let mut info = TlsInfo::default();
    if c.0.is_empty() {
        return Some(info);
    }
    let mut ex = Cursor(c.bytes16()?);
    if !c.0.is_empty() {
        return None;
    }
    while !ex.0.is_empty() {
        let kind = ex.u16()?;
        let mut e = Cursor(ex.bytes16()?);
        match kind {
            0 if info.sni.is_none() => {
                let mut names = Cursor(e.bytes16()?);
                if !e.0.is_empty() {
                    return None;
                }
                while !names.0.is_empty() {
                    let ty = names.take(1)?[0];
                    let name = names.bytes16()?;
                    if ty == 0 && info.sni.is_none() {
                        info.sni = hostname(name);
                    }
                }
            }
            16 if info.alpn.is_empty() => {
                let mut protos = Cursor(e.bytes16()?);
                if !e.0.is_empty() {
                    return None;
                }
                while !protos.0.is_empty() {
                    let entry = protos.bytes8()?;
                    if info.alpn.len() < 4
                        && !entry.is_empty()
                        && entry.iter().all(u8::is_ascii_graphic)
                    {
                        info.alpn.push(std::str::from_utf8(entry).ok()?.to_string());
                    }
                }
            }
            0x0033 => {
                let mut shares = Cursor(e.bytes16()?);
                if !e.0.is_empty() {
                    return None;
                }
                while !shares.0.is_empty() {
                    let group = shares.u16()?;
                    if shares.bytes16()?.is_empty() {
                        return None;
                    }
                    info.pq_kex |= matches!(group, 0x11eb..=0x11ed | 0x6399);
                }
            }
            0xfe0d => info.ech = true,
            _ => {}
        }
    }
    Some(info)
}

pub fn client_hello(data: &[u8]) -> Parsed<TlsInfo> {
    let mut input = data;
    let mut handshake = Vec::new();
    while !input.is_empty() {
        if input[0] != 22 {
            return Parsed::Invalid;
        }
        if input.len() < 5 {
            return Parsed::NeedMore;
        }
        let version = u16::from_be_bytes([input[1], input[2]]);
        let length = u16::from_be_bytes([input[3], input[4]]) as usize;
        if !(0x0300..=0x0304).contains(&version) || !(1..=MAX_HANDSHAKE).contains(&length) {
            return Parsed::Invalid;
        }
        let record = &input[5..5 + length.min(input.len() - 5)];
        if handshake.len() + record.len() > MAX_HANDSHAKE + 4 {
            return Parsed::Invalid;
        }
        handshake.extend_from_slice(record);
        if handshake.len() >= 4 {
            if handshake[0] != 1 {
                return Parsed::Invalid;
            }
            let n = u32::from_be_bytes([0, handshake[1], handshake[2], handshake[3]]) as usize;
            if n > MAX_HANDSHAKE {
                return Parsed::Invalid;
            }
            if let Some(body) = handshake.get(4..4 + n) {
                return hello(body).map_or(Parsed::Invalid, Parsed::Done);
            }
        }
        if record.len() != length {
            return Parsed::NeedMore;
        }
        input = &input[5 + length..];
    }
    Parsed::NeedMore
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_across_record_boundary() {
        let mut payload = vec![0; 34];
        payload.extend([0, 0, 2, 0x13, 1, 1, 0, 0, 20, 0, 0, 0, 16, 0, 14, 0, 0, 11]);
        payload.extend(b"EXAMPLE.org");
        let mut data = vec![
            22,
            3,
            3,
            0,
            4,
            1,
            0,
            0,
            payload.len() as u8,
            22,
            3,
            3,
            0,
            payload.len() as u8,
        ];
        data.extend(payload);
        assert_eq!(client_hello(&data[..8]), Parsed::NeedMore);
        assert_eq!(
            client_hello(&data),
            Parsed::Done(TlsInfo {
                sni: Some("example.org".into()),
                ..Default::default()
            })
        );
    }
}
