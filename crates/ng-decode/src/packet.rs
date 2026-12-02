use super::{CaptureLink, Pktap, get};
use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    Truncated,
    Malformed,
    Unsupported,
    OrphanFragment,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    In,
    Out,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpMeta {
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    pub window: u16,
}
#[derive(Debug)]
pub struct Decoded<'a> {
    pub src: IpAddr,
    pub dst: IpAddr,
    pub proto: u8,
    pub sport: u16,
    pub dport: u16,
    pub ip_len: u32,
    pub l4_len: u32,
    pub tcp: Option<TcpMeta>,
    pub payload: &'a [u8],
    /// Offsets into the original capture record, for offline fixture rewriting.
    pub ip_offset: usize,
    pub transport_offset: usize,
    pub dir: Dir,
    pub iface: &'a str,
    pub pid: i32,
    pub epid: i32,
    pub comm: &'a str,
    pub ecomm: &'a str,
    pub flags: u16,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FragKey {
    src: IpAddr,
    dst: IpAddr,
    id: u32,
    proto: u8,
}
struct Fragment {
    ports: (u16, u16),
    proto: u8,
    intervals: Vec<(u32, u32)>,
    created: u64,
}
#[derive(Default)]
pub struct Decoder {
    fragments: HashMap<FragKey, Fragment>,
    order: VecDeque<(FragKey, u64)>,
}
fn be16(b: &[u8], at: usize) -> Result<u16, DecodeError> {
    Ok(u16::from_be_bytes(get(b, at)?))
}
fn be32(b: &[u8], at: usize) -> Result<u32, DecodeError> {
    Ok(u32::from_be_bytes(get(b, at)?))
}
fn ethernet(data: &[u8]) -> Result<(&[u8], u8), DecodeError> {
    let mut kind = be16(data, 12)?;
    let mut offset = 14;
    if kind == 0x8100 {
        kind = be16(data, 16)?;
        offset = 18;
    }
    let version = match kind {
        0x0800 => 4,
        0x86dd => 6,
        _ => return Err(DecodeError::Unsupported),
    };
    Ok((&data[offset..], version))
}
fn network(data: &[u8], dlt: u32) -> Result<(&[u8], u8), DecodeError> {
    match dlt {
        1 => ethernet(data),
        9 => {
            // PPP may omit the HDLC address/control bytes and the high zero protocol byte.
            let frame = data.strip_prefix(&[0xff, 0x03]).unwrap_or(data);
            let (protocol, ip) = match frame {
                [0x00, protocol, ip @ ..] | [protocol, ip @ ..] if protocol & 1 != 0 => {
                    (*protocol, ip)
                }
                [] | [0x00] => return Err(DecodeError::Truncated),
                _ => return Err(DecodeError::Unsupported),
            };
            match protocol {
                0x21 => Ok((ip, 4)),
                0x57 => Ok((ip, 6)),
                _ => Err(DecodeError::Unsupported),
            }
        }
        0 | 108 => {
            let raw = get(data, 0)?;
            let af = if dlt == 0 {
                u32::from_ne_bytes(raw)
            } else {
                u32::from_be_bytes(raw)
            };
            let v = match af {
                2 => 4,
                24 | 28 | 30 => 6,
                _ => return Err(DecodeError::Unsupported),
            };
            Ok((&data[4..], v))
        }
        12 | 14 | 101 => Ok((data, data.first().ok_or(DecodeError::Truncated)? >> 4)),
        _ => Err(DecodeError::Unsupported),
    }
}
impl Decoder {
    pub fn decode<'a>(
        &mut self,
        dlt: u32,
        data: &'a [u8],
        ts_us: u64,
    ) -> Result<Decoded<'a>, DecodeError> {
        self.decode_if(dlt, data, ts_us, |_, _| true)?
            .ok_or(DecodeError::Malformed)
    }

    /// Inspect the link metadata and captured IP bytes before fragment state
    /// changes. A rejected observation does not consume decoder state.
    pub fn decode_if<'a>(
        &mut self,
        link: impl Into<CaptureLink<'a>>,
        data: &'a [u8],
        ts_us: u64,
        keep: impl FnOnce(&Pktap<'_>, &[u8]) -> bool,
    ) -> Result<Option<Decoded<'a>>, DecodeError> {
        let meta = link.into().metadata(data)?;
        let payload = data.get(meta.length..).ok_or(DecodeError::Truncated)?;
        let (ip, version) = network(payload, meta.dlt)?;
        if !keep(&meta, ip) {
            return Ok(None);
        }
        let ip_offset = data.len() - ip.len();
        if ip.first().ok_or(DecodeError::Truncated)? >> 4 != version {
            return Err(DecodeError::Malformed);
        }
        let (src, dst, mut next, mut pos, ip_len, mut frag) = match version {
            4 => {
                let ihl = usize::from(ip[0] & 15) * 4;
                let len = usize::from(be16(ip, 2)?);
                if ihl < 20 || len < ihl {
                    return Err(DecodeError::Malformed);
                }
                ip.get(..ihl).ok_or(DecodeError::Truncated)?;
                let word = be16(ip, 6)?;
                let f = (word & 0x3fff != 0).then(|| {
                    (
                        u32::from(be16(ip, 4).unwrap()),
                        u32::from(word & 0x1fff) * 8,
                        word & 0x2000 != 0,
                        ihl,
                        ip[9],
                    )
                });
                (
                    IpAddr::V4(Ipv4Addr::from(get::<4>(ip, 12)?)),
                    IpAddr::V4(Ipv4Addr::from(get::<4>(ip, 16)?)),
                    ip[9],
                    ihl,
                    len,
                    f,
                )
            }
            6 => {
                let len = usize::from(be16(ip, 4)?);
                if len == 0 {
                    return Err(DecodeError::Unsupported);
                }
                (
                    IpAddr::V6(Ipv6Addr::from(get::<16>(ip, 8)?)).to_canonical(),
                    IpAddr::V6(Ipv6Addr::from(get::<16>(ip, 24)?)).to_canonical(),
                    ip[6],
                    40,
                    len + 40,
                    None,
                )
            }
            _ => return Err(DecodeError::Unsupported),
        };
        let ip = &ip[..ip_len.min(ip.len())];
        let mut exts = 0;
        while version == 6 && matches!(next, 0 | 43 | 44 | 60 | 51) {
            exts += 1;
            if exts > 8 {
                return Err(DecodeError::Malformed);
            }
            let following = *ip.get(pos).ok_or(DecodeError::Truncated)?;
            let n = *ip.get(pos + 1).ok_or(DecodeError::Truncated)? as usize;
            let size = match next {
                44 => 8,
                51 => (n + 2) * 4,
                _ => (n + 1) * 8,
            };
            if pos + size > ip_len {
                return Err(DecodeError::Malformed);
            }
            ip.get(..pos + size).ok_or(DecodeError::Truncated)?;
            if next == 44 {
                if frag.is_some() {
                    return Err(DecodeError::Malformed);
                }
                let word = be16(ip, pos + 2)?;
                frag = Some((
                    be32(ip, pos + 4)?,
                    u32::from(word & 0xfff8),
                    word & 1 != 0,
                    pos + 8,
                    following,
                ));
            }
            pos += size;
            next = following;
            if frag.is_some_and(|(_, off, _, _, _)| off > 0) {
                break;
            }
        }
        let mut p = Decoded {
            ip_offset,
            transport_offset: ip_offset + pos,
            src,
            dst,
            proto: next,
            sport: 0,
            dport: 0,
            ip_len: ip_len as u32,
            l4_len: 0,
            tcp: None,
            payload: &[],
            dir: match meta.flags & 3 {
                1 => Dir::In,
                2 => Dir::Out,
                _ => Dir::Unknown,
            },
            iface: meta.iface,
            comm: meta.comm,
            ecomm: meta.ecomm,
            pid: meta.pid,
            epid: meta.epid,
            flags: 0,
        };
        for (from, to) in [(0x8000, 1), (0x4000, 2), (0x10000, 4), (4, 8)] {
            if meta.flags & from != 0 {
                p.flags |= to;
            }
        }
        if meta.iface == "lo0" || (src.is_loopback() && dst.is_loopback()) {
            p.flags |= 128;
        }
        let tail = frag.is_some_and(|(_, o, _, _, _)| o != 0);
        if !tail {
            let body = ip.get(pos..).ok_or(DecodeError::Truncated)?;
            let avail = ip_len - pos;
            match next {
                6 => {
                    if avail < 20 {
                        return Err(DecodeError::Malformed);
                    }
                    let len = usize::from(*body.get(12).ok_or(DecodeError::Truncated)? >> 4) * 4;
                    if len < 20 || len > avail {
                        return Err(DecodeError::Malformed);
                    }
                    p.payload = body.get(len..).ok_or(DecodeError::Truncated)?;
                    p.sport = be16(body, 0)?;
                    p.dport = be16(body, 2)?;
                    p.tcp = Some(TcpMeta {
                        seq: be32(body, 4)?,
                        ack: be32(body, 8)?,
                        flags: body[13],
                        window: be16(body, 14)?,
                    });
                    p.l4_len = (avail - len) as u32;
                }
                17 => {
                    if avail < 8 {
                        return Err(DecodeError::Malformed);
                    }
                    let udp_len = usize::from(be16(body, 4)?);
                    if udp_len < 8
                        || (udp_len > avail && !frag.is_some_and(|(_, _, more, _, _)| more))
                    {
                        return Err(DecodeError::Malformed);
                    }
                    let body = body
                        .get(..body.len().min(udp_len))
                        .ok_or(DecodeError::Truncated)?;
                    p.payload = body.get(8..).ok_or(DecodeError::Truncated)?;
                    p.sport = be16(body, 0)?;
                    p.dport = be16(body, 2)?;
                    p.l4_len = (avail.min(udp_len) - 8) as u32;
                }
                1 | 58 | 50 => {}
                _ => return Err(DecodeError::Unsupported),
            }
        }
        if let Some((id, offset, more, base, proto)) = frag
            && (more || offset != 0)
        {
            let key = FragKey {
                src,
                dst,
                id,
                proto,
            };
            let size = (ip_len - base) as u32;
            if size == 0 || (more && !size.is_multiple_of(8)) || offset + size > 65535 {
                return Err(DecodeError::Malformed);
            }
            self.expire(ts_us);
            if offset == 0 {
                if let Some(entry) = self.fragments.get_mut(&key) {
                    entry.intervals.clear();
                    return Err(DecodeError::Malformed);
                }
                if self.fragments.len() >= 4096 {
                    self.evict();
                }
                self.fragments.insert(
                    key,
                    Fragment {
                        ports: (p.sport, p.dport),
                        proto: p.proto,
                        intervals: vec![(0, size)],
                        created: ts_us,
                    },
                );
                self.order.push_back((key, ts_us));
            } else {
                let f = self
                    .fragments
                    .get_mut(&key)
                    .ok_or(DecodeError::OrphanFragment)?;
                if f.intervals.is_empty()
                    || f.intervals.len() >= 64
                    || f.intervals
                        .iter()
                        .any(|&(lo, hi)| offset < hi && offset + size > lo)
                {
                    f.intervals.clear();
                    return Err(DecodeError::Malformed);
                }
                f.intervals.push((offset, offset + size));
                (p.sport, p.dport) = f.ports;
                p.proto = f.proto;
                p.flags |= 16;
            }
        }
        Ok(Some(p))
    }
    fn evict(&mut self) {
        if let Some((key, time)) = self.order.pop_front()
            && self.fragments.get(&key).is_some_and(|e| e.created == time)
        {
            self.fragments.remove(&key);
        }
    }
    fn expire(&mut self, now: u64) {
        while self
            .order
            .front()
            .is_some_and(|(_, t)| now.saturating_sub(*t) >= 30_000_000)
        {
            self.evict();
        }
    }
}
