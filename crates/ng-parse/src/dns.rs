use crate::hostname;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Debug)]
pub struct DnsMessage {
    pub id: u16,
    pub response: bool,
    pub question: String,
    pub addresses: Vec<(IpAddr, u32)>,
}

fn word(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn name(b: &[u8], offset: &mut usize) -> Option<String> {
    let mut pos = *offset;
    let mut end = None;
    let mut hops = 0;
    let mut out = Vec::new();
    loop {
        let first = *b.get(pos)?;
        if first & 0xc0 == 0xc0 {
            let to = (word(b, pos)? & 0x3fff) as usize;
            if to >= pos || hops == 16 {
                return None;
            }
            end.get_or_insert(pos + 2);
            pos = to;
            hops += 1;
            continue;
        }
        if first > 63 {
            return None;
        }
        pos += 1;
        if first == 0 {
            break;
        }
        if !out.is_empty() {
            out.push(b'.');
        }
        out.extend(b.get(pos..pos + first as usize)?);
        if out.len() > 253 {
            return None;
        }
        pos += first as usize;
    }
    *offset = end.unwrap_or(pos);
    if out.is_empty() {
        return Some(String::new());
    }
    hostname(&out)
}

pub fn dns_message(b: &[u8]) -> Option<DnsMessage> {
    let id = word(b, 0)?;
    let flags = word(b, 2)?;
    if flags & 0x780f != 0 || word(b, 4)? != 1 {
        return None;
    }
    let count = word(b, 6)? as usize;
    if count > 256 {
        return None;
    }
    let mut at = 12;
    let question = name(b, &mut at)?;
    if question.is_empty() || word(b, at + 2)? != 1 {
        return None;
    }
    at += 4;
    let mut aliases = HashMap::new();
    let mut hosts = Vec::new();
    for _ in 0..count {
        let owner = name(b, &mut at)?;
        let ty = word(b, at)?;
        let class = word(b, at + 2)?;
        let ttl = u32::from_be_bytes(b.get(at + 4..at + 8)?.try_into().ok()?);
        let len = word(b, at + 8)? as usize;
        at += 10;
        let end = at + len;
        let bytes = b.get(at..end)?;
        if class == 1 {
            match (ty, len) {
                (1, 4) => hosts.push((
                    owner,
                    IpAddr::from(Ipv4Addr::from(<[u8; 4]>::try_from(bytes).ok()?)),
                    ttl,
                )),
                (28, 16) => hosts.push((
                    owner,
                    IpAddr::from(Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?)),
                    ttl,
                )),
                (5, _) => {
                    let mut p = at;
                    let target = name(b, &mut p)?;
                    if p != end {
                        return None;
                    }
                    aliases.insert(owner, target);
                }
                (64 | 65, n) if n >= 3 => {
                    let mut pos = at + 2;
                    let target = name(b, &mut pos)?;
                    if pos > end {
                        return None;
                    }
                    if word(b, at)? == 0 && !target.is_empty() {
                        aliases.insert(owner.clone(), target);
                    }
                    while pos < end {
                        let param = word(b, pos)?;
                        let n = word(b, pos + 2)? as usize;
                        pos += 4;
                        if pos + n > end {
                            return None;
                        }
                        match param {
                            4 if n.is_multiple_of(4) => {
                                for v in b[pos..pos + n].chunks_exact(4) {
                                    hosts.push((
                                        owner.clone(),
                                        IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(v).ok()?)),
                                        ttl,
                                    ));
                                }
                            }
                            6 if n.is_multiple_of(16) => {
                                for v in b[pos..pos + n].chunks_exact(16) {
                                    hosts.push((
                                        owner.clone(),
                                        IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(v).ok()?)),
                                        ttl,
                                    ));
                                }
                            }
                            _ => {}
                        }
                        if hosts.len() > 4096 {
                            return None;
                        }
                        pos += n;
                    }
                }
                _ => {}
            }
        }
        at = end;
    }
    let mut chain = vec![question.clone()];
    for _ in 0..16 {
        let Some(next) = aliases.get(chain.last()?) else {
            break;
        };
        if chain.contains(next) {
            return None;
        }
        chain.push(next.clone());
    }
    Some(DnsMessage {
        id,
        response: flags & 0x8000 != 0,
        question,
        addresses: hosts
            .into_iter()
            .filter(|(owner, _, _)| chain.contains(owner))
            .map(|(_, ip, ttl)| (ip, ttl))
            .collect(),
    })
}
