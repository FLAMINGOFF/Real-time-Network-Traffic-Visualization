//! Passive ClientHello lookup in QUIC v1/v2 client Initial packets.
use crate::{MAX_HANDSHAKE, Parsed, Reassembly, TlsInfo};
use aes::{
    Aes128,
    cipher::{Block, BlockCipherEncrypt, KeyInit},
};
use aes_gcm::{
    Aes128Gcm,
    aead::{Aead, Payload},
};
use hkdf::Hkdf;
use sha2::Sha256;

const V1_SALT: [u8; 20] = [
    0x38, 0x76, 0x2c, 0xf7, 0xf5, 0x59, 0x34, 0xb3, 0x4d, 0x17, 0x9a, 0xe6, 0xa4, 0xc8, 0x0c, 0xad,
    0xcc, 0xbb, 0x7f, 0x0a,
];
const V2_SALT: [u8; 20] = [
    0x0d, 0xed, 0xe3, 0xde, 0xf7, 0x00, 0xa6, 0xdb, 0x81, 0x93, 0x81, 0xbe, 0x6e, 0x26, 0x9d, 0xcb,
    0xf9, 0xbd, 0x2e, 0xd9,
];

fn label<const N: usize>(secret: &Hkdf<Sha256>, name: &str) -> Option<[u8; N]> {
    let mut context = Vec::new();
    context.extend_from_slice(&(N as u16).to_be_bytes());
    context.push((6 + name.len()) as u8);
    context.extend_from_slice(b"tls13 ");
    context.extend_from_slice(name.as_bytes());
    context.push(0);
    let mut out = [0; N];
    secret.expand(&context, &mut out).ok()?;
    Some(out)
}

fn number(bytes: &[u8], pos: &mut usize) -> Option<usize> {
    let first = *bytes.get(*pos)?;
    let size = 1_usize << (first >> 6);
    let var = bytes.get(*pos..*pos + size)?;
    let mut n = u64::from(first & 63);
    for &b in &var[1..] {
        n = n * 256 + u64::from(b);
    }
    *pos += size;
    usize::try_from(n).ok()
}
fn next_initial(packet: &[u8]) -> Option<(usize, Vec<u8>)> {
    let first = *packet.first()?;
    if first & 0xc0 != 0xc0 {
        return None;
    }
    let version = u32::from_be_bytes(packet.get(1..5)?.try_into().ok()?);
    let v2 = match (version, (first >> 4) & 3) {
        (1, 0) => false,
        (0x6b3343cf, 1) => true,
        _ => return None,
    };
    let dl = usize::from(*packet.get(5)?);
    if dl > 20 {
        return None;
    }
    let dcid = packet.get(6..6 + dl)?;
    let sl = usize::from(*packet.get(6 + dl)?);
    if sl > 20 {
        return None;
    }
    let mut at = 7 + dl + sl;
    let token_len = number(packet, &mut at)?;
    at = at.checked_add(token_len)?;
    let size = number(packet, &mut at)?;
    let end = at.checked_add(size)?;
    let wire = packet.get(..end)?;
    if size > 65535 || at > 4096 {
        return None;
    }
    let sample = wire.get(at + 4..at + 20)?;
    let mut mask = Block::<Aes128>::default();
    mask.copy_from_slice(sample);
    let initial = Hkdf::<Sha256>::new(Some(if v2 { &V2_SALT } else { &V1_SALT }), dcid);
    let client = Hkdf::<Sha256>::from_prk(&label::<32>(&initial, "client in")?).ok()?;
    let hp = label::<16>(&client, if v2 { "quicv2 hp" } else { "quic hp" })?;
    Aes128::new((&hp).into()).encrypt_block(&mut mask);
    let unmasked = first ^ (mask[0] & 15);
    let pn_len = usize::from(unmasked & 3) + 1;
    let mut header = wire.get(..at + pn_len)?.to_vec();
    header[0] = unmasked;
    let mut number = 0_u32;
    for i in 0..pn_len {
        header[at + i] ^= mask[1 + i];
        number = number * 256 + u32::from(header[at + i]);
    }
    let key = label::<16>(&client, if v2 { "quicv2 key" } else { "quic key" })?;
    let mut nonce = label::<12>(&client, if v2 { "quicv2 iv" } else { "quic iv" })?;
    for (dst, b) in nonce[8..].iter_mut().zip(number.to_be_bytes()) {
        *dst ^= b;
    }
    let plain = Aes128Gcm::new((&key).into())
        .decrypt(
            (&nonce).into(),
            Payload {
                msg: &wire[at + pn_len..],
                aad: &header,
            },
        )
        .ok()?;
    Some((end, plain))
}

pub struct QuicInitial {
    window: Reassembly,
    datagrams: u8,
}
impl Default for QuicInitial {
    fn default() -> Self {
        Self {
            window: Reassembly::starting_at(0),
            datagrams: 0,
        }
    }
}
impl QuicInitial {
    pub fn push(&mut self, mut data: &[u8]) -> Parsed<TlsInfo> {
        if self.datagrams >= 4 {
            return Parsed::Invalid;
        }
        self.datagrams += 1;
        while !data.is_empty() {
            let Some((used, plain)) = next_initial(data) else {
                break;
            };
            data = &data[used..];
            let mut at = 0;
            while at < plain.len() {
                let Some(ty) = number(&plain, &mut at) else {
                    return Parsed::Invalid;
                };
                match ty {
                    0 | 1 => {}
                    2 | 3 => {
                        if number(&plain, &mut at).is_none() || number(&plain, &mut at).is_none() {
                            return Parsed::Invalid;
                        }
                        let Some(ranges) = number(&plain, &mut at) else {
                            return Parsed::Invalid;
                        };
                        if ranges > 256 {
                            return Parsed::Invalid;
                        }
                        for _ in 0..1 + 2 * ranges + if ty == 3 { 3 } else { 0 } {
                            if number(&plain, &mut at).is_none() {
                                return Parsed::Invalid;
                            }
                        }
                    }
                    6 => {
                        let (Some(offset), Some(len)) =
                            (number(&plain, &mut at), number(&plain, &mut at))
                        else {
                            return Parsed::Invalid;
                        };
                        if offset > MAX_HANDSHAKE
                            || len > MAX_HANDSHAKE - offset
                            || len > plain.len() - at
                        {
                            return Parsed::Invalid;
                        }
                        let Some(prefix) = self.window.push(offset as u32, &plain[at..at + len])
                        else {
                            return Parsed::Invalid;
                        };
                        at += len;
                        if prefix.len() >= 4 {
                            if prefix[0] != 1 {
                                return Parsed::Invalid;
                            }
                            let length =
                                u32::from_be_bytes([0, prefix[1], prefix[2], prefix[3]]) as usize;
                            if length > MAX_HANDSHAKE {
                                return Parsed::Invalid;
                            }
                            if let Some(body) = prefix.get(4..4 + length) {
                                return crate::tls::hello(body)
                                    .map_or(Parsed::Invalid, Parsed::Done);
                            }
                        }
                    }
                    _ => break,
                }
            }
        }
        if self.datagrams == 4 {
            Parsed::Invalid
        } else {
            Parsed::NeedMore
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ietf_client_initials_reveal_handshake() {
        for bytes in [
            include_bytes!("../tests/vectors/rfc9001-client-initial.bin").as_slice(),
            include_bytes!("../tests/vectors/rfc9369-client-initial.bin").as_slice(),
        ] {
            let Parsed::Done(info) = QuicInitial::default().push(bytes) else {
                panic!("initial did not parse");
            };
            assert_eq!(info.sni.as_deref(), Some("example.com"));
            let mut bad = bytes.to_vec();
            *bad.last_mut().unwrap() ^= 1;
            assert!(!matches!(
                QuicInitial::default().push(&bad),
                Parsed::Done(_)
            ));
        }
    }
}
