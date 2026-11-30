#![forbid(unsafe_code)]
use ng_decode::{Decoded, Decoder, MAX_PCAP_PACKET, PcapPacket, PcapReader, PcapWriter};
use std::{
    env,
    fs::File,
    io::{self, BufReader, Write},
    net::IpAddr,
    path::PathBuf,
};

fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}
fn checksum_after_replacement(checksum: u16, old: &[u8], new: &[u8]) -> u16 {
    let mut sum = u32::from(!checksum);
    for (a, b) in old.chunks_exact(2).zip(new.chunks_exact(2)) {
        sum += u32::from(!u16::from_be_bytes([a[0], a[1]]))
            + u32::from(u16::from_be_bytes([b[0], b[1]]));
    }
    while sum > 65535 {
        sum = (sum & 65535) + (sum >> 16);
    }
    !(sum as u16)
}
fn update(buf: &mut [u8], pos: usize, old: &[u8], new: &[u8], udp: bool) -> Option<()> {
    let b = buf.get_mut(pos..pos + 2)?;
    let orig = u16::from_be_bytes(b.try_into().ok()?);
    if udp && orig == 0 {
        return Some(());
    }
    let value = checksum_after_replacement(orig, old, new);
    b.copy_from_slice(&(if udp && value == 0 { 65535 } else { value }).to_be_bytes());
    Some(())
}
fn field(out: &mut [u8], s: &str) {
    let n = s.len().min(out.len() - 1);
    out[..n].copy_from_slice(&s.as_bytes()[..n]);
}
fn rewrite(record: &PcapPacket, p: &Decoded<'_>, local: IpAddr) -> Option<PcapPacket> {
    let ip = &record.data[p.ip_offset..];
    let mut ip = ip[..ip.len().min(p.ip_len as usize)].to_vec();
    let v = ip[0] >> 4;
    let src = p.src == local;
    let (at, new): (usize, Vec<u8>) = match (v, src) {
        (4, true) => (12, vec![192, 0, 2, 1]),
        (4, false) => (16, vec![192, 0, 2, 1]),
        (6, true) => (
            8,
            vec![0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
        ),
        (6, false) => (
            24,
            vec![0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
        ),
        _ => return None,
    };
    // Drop source/routing options because they can encode additional host addresses.
    if v == 4 && ip[0] & 15 != 5 || v == 6 && !matches!(ip[6], 6 | 17 | 44) {
        return None;
    }
    let old = ip.get(at..at + new.len())?.to_vec();
    ip[at..at + new.len()].copy_from_slice(&new);
    if v == 4 {
        update(&mut ip, 10, &old, &new, false)?;
    }
    if p.flags & 16 == 0 {
        update(
            &mut ip,
            p.transport_offset - p.ip_offset + if p.proto == 6 { 16 } else { 6 },
            &old,
            &new,
            p.proto == 17,
        )?;
    }
    let mut data = vec![0; 108];
    data[0] = 108;
    data[4] = 1;
    data[8] = 12;
    field(&mut data[12..36], p.iface);
    let mut flags = match p.dir {
        ng_decode::Dir::In => 1u32,
        ng_decode::Dir::Out => 2,
        _ => 0,
    };
    for (mask, original) in [(1, 0x8000), (2, 0x4000), (4, 0x10000), (8, 4)] {
        if p.flags & mask != 0 {
            flags |= original;
        }
    }
    data[36..40].copy_from_slice(&flags.to_le_bytes());
    data[40] = if v == 4 { 2 } else { 30 };
    data[52..56].copy_from_slice(&p.pid.to_le_bytes());
    field(&mut data[56..76], p.comm);
    data[84..88].copy_from_slice(&p.epid.to_le_bytes());
    field(&mut data[88..108], p.ecomm);
    data.extend(ip);
    Some(PcapPacket {
        ts_us: record.ts_us,
        original_len: p.ip_len + 108,
        data,
    })
}
fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let usage = "pcapanon IN.pcap OUT.pcap --local IP --peer IP";
    let input = PathBuf::from(args.next().ok_or_else(|| invalid(usage))?);
    let output = PathBuf::from(args.next().ok_or_else(|| invalid(usage))?);
    let mut local = None;
    let mut peer = None;
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .and_then(|x| x.into_string().ok())
            .and_then(|s| s.parse::<IpAddr>().ok())
            .ok_or_else(|| invalid(usage))?;
        if flag == "--local" {
            local = Some(value);
        } else if flag == "--peer" {
            peer = Some(value);
        } else {
            return Err(invalid(usage));
        }
    }
    let (local, peer) = local.zip(peer).ok_or_else(|| invalid(usage))?;
    if local == peer || local.is_ipv4() != peer.is_ipv4() {
        return Err(invalid(
            "local and peer addresses must be distinct and share a family",
        ));
    }
    let mut reader = PcapReader::new(BufReader::new(File::open(input)?))?;
    let mut decoder = Decoder::default();
    let mut out = Vec::new();
    let mut kept = 0;
    let mut total = 24;
    {
        let mut w = PcapWriter::new(&mut out, 258, MAX_PCAP_PACKET as u32)?;
        while let Some(rec) = reader.next_packet()? {
            let Ok(p) = decoder.decode(reader.dlt, &rec.data, rec.ts_us) else {
                continue;
            };
            if !(matches!(p.proto, 6 | 17)
                && ((p.src, p.dst) == (local, peer) || (p.src, p.dst) == (peer, local)))
            {
                continue;
            }
            if let Some(packet) = rewrite(&rec, &p, local) {
                total += 16 + packet.data.len();
                if total > 5 * 1024 * 1024 {
                    return Err(invalid("output exceeds 5 MiB fixture limit"));
                }
                w.write_packet(&packet)?;
                kept += 1;
            }
        }
    }
    if kept == 0 {
        return Err(invalid("no matching TCP/UDP packets"));
    }
    let mut file = File::create_new(&output)?;
    if let Err(err) = file.write_all(&out).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(output);
        return Err(err);
    }
    println!("{kept} packets written");
    Ok(())
}
