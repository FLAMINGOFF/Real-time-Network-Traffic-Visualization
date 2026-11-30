//! Curate one controlled TCP connection on a hosted macOS runner.
#![forbid(unsafe_code)]
#[cfg(target_os = "macos")]
mod native {
    use ng_capture::{LiveCapture, PacketProcessor};
    use ng_decode::{Decoder, Dir, PcapPacket, PcapWriter};
    use ng_proto::{CaptureConfig, CaptureMode, InterfaceSelection, LoopbackMode};
    use std::{
        io::{self, BufRead, Write},
        net::{IpAddr, Ipv4Addr},
        time::{Duration, Instant},
    };

    const REQUEST:&[u8]=b"GET /fixture HTTP/1.1\r\nHost: fixture.example\r\nUser-Agent: NetGlobeFixture/1\r\nAccept: */*\r\n\r\n";
    const RESPONSE: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
    fn invalid(s: &str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, s)
    }
    struct Sample {
        ts: u64,
        native_direction: Dir,
        out: bool,
        seq: u32,
        ack: u32,
        flags: u8,
        win: u16,
        claimed_curl: Option<i32>,
        payload: Vec<u8>,
    }
    fn observed_pairs(samples: &[Sample]) -> usize {
        let mut paired = vec![false; samples.len()];
        let mut count = 0;
        for (i, recv) in samples.iter().enumerate() {
            if recv.native_direction != Dir::In {
                continue;
            }
            if let Some(j) = (0..i).rev().find(|&j| {
                let sent = &samples[j];
                !paired[j]
                    && sent.native_direction == Dir::Out
                    && recv.ts.checked_sub(sent.ts).is_some_and(|t| t <= 2_000)
                    && (
                        sent.out,
                        sent.seq,
                        sent.ack,
                        sent.flags,
                        sent.win,
                        &sent.payload,
                    ) == (
                        recv.out,
                        recv.seq,
                        recv.ack,
                        recv.flags,
                        recv.win,
                        &recv.payload,
                    )
            }) {
                paired[j] = true;
                count += 1;
            }
        }
        count
    }
    fn checksum(bytes: &[u8]) -> u16 {
        let mut n = 0u32;
        for c in bytes.chunks(2) {
            n += u32::from(u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]));
        }
        while n > 65535 {
            n = (n & 65535) + (n >> 16);
        }
        !(n as u16)
    }
    fn encode(s: &Sample, base: [u32; 2], curl: i32, start: u64) -> PcapPacket {
        let i = usize::from(!s.out);
        let src = [[192, 0, 2, 1], [198, 51, 100, 1]];
        let ports = [52001u16, 18080];
        let mut tcp = vec![0; 20];
        tcp[..2].copy_from_slice(&ports[i].to_be_bytes());
        tcp[2..4].copy_from_slice(&ports[1 - i].to_be_bytes());
        let seq = s
            .seq
            .wrapping_sub(base[i])
            .wrapping_add(10000 * (i as u32 + 1));
        let ack = if s.flags & 16 != 0 {
            s.ack
                .wrapping_sub(base[1 - i])
                .wrapping_add(10000 * ((1 - i) as u32 + 1))
        } else {
            0
        };
        tcp[4..8].copy_from_slice(&seq.to_be_bytes());
        tcp[8..12].copy_from_slice(&ack.to_be_bytes());
        tcp[12] = 0x50;
        tcp[13] = s.flags;
        tcp[14..16].copy_from_slice(&s.win.to_be_bytes());
        tcp.extend_from_slice(&s.payload);
        let mut pseudo = Vec::new();
        pseudo.extend(src[i]);
        pseudo.extend(src[1 - i]);
        pseudo.extend([0, 6]);
        pseudo.extend((tcp.len() as u16).to_be_bytes());
        pseudo.extend(&tcp);
        tcp[16..18].copy_from_slice(&checksum(&pseudo).to_be_bytes());
        let mut ip = vec![0; 20];
        ip[0] = 0x45;
        ip[2..4].copy_from_slice(&(20 + tcp.len() as u16).to_be_bytes());
        ip[8] = 64;
        ip[9] = 6;
        ip[12..16].copy_from_slice(&src[i]);
        ip[16..].copy_from_slice(&src[1 - i]);
        let sum = checksum(&ip);
        ip[10..12].copy_from_slice(&sum.to_be_bytes());
        let mut data = vec![0; 108];
        data[0] = 108;
        data[4] = 1;
        data[8] = 12;
        data[12..15].copy_from_slice(b"lo0");
        data[36] = if s.out { 2 } else { 1 };
        data[40] = 2;
        if s.claimed_curl == Some(curl) {
            data[52..56].copy_from_slice(&500i32.to_le_bytes());
            data[56..60].copy_from_slice(b"curl");
        }
        data.extend(ip);
        data.extend(tcp);
        PcapPacket {
            ts_us: 1_000_000 + s.ts.saturating_sub(start),
            original_len: data.len() as u32,
            data,
        }
    }
    pub(super) fn run() -> io::Result<()> {
        let ports: Vec<u16> = std::env::args()
            .skip(1)
            .map(|s| s.parse().map_err(|_| invalid("expected two fixture ports")))
            .collect::<Result<_, _>>()?;
        let [client, server] = ports.as_slice() else {
            return Err(invalid("expected two fixture ports"));
        };
        if client == server || *client < 1024 || *server < 1024 {
            return Err(invalid("invalid fixture ports"));
        }
        let conf = CaptureConfig {
            interfaces: InterfaceSelection::Only(vec!["lo0".into()]),
            loopback: LoopbackMode::Full,
            ..Default::default()
        };
        let mut capture = LiveCapture::open(&conf)?;
        if capture.started().mode != CaptureMode::Pktap {
            return Err(invalid("native PKTAP unavailable"));
        }
        eprintln!("capture-ready");
        let until = Instant::now() + Duration::from_secs(6);
        let mut samples = Vec::new();
        let mut dec = Decoder::default();
        let mut live = PacketProcessor::new(conf);
        let mut versions = [0usize; 2];
        while Instant::now() < until {
            let Some((dlt, packet)) = capture.next_raw_packet()? else {
                continue;
            };
            let Ok(p) = dec.decode(dlt, &packet.data, packet.ts_us) else {
                continue;
            };
            let Some(tcp) = p.tcp else {
                continue;
            };
            if p.iface != "lo0" || p.src != IpAddr::V4(Ipv4Addr::LOCALHOST) || p.dst != p.src {
                continue;
            }
            let out = (p.sport, p.dport) == (*client, *server);
            if !out && (p.sport, p.dport) != (*server, *client) {
                continue;
            }
            let allowed = if out { REQUEST } else { RESPONSE };
            if !p.payload.is_empty()
                && (p.payload.len() > allowed.len()
                    || !allowed.windows(p.payload.len()).any(|v| v == p.payload))
            {
                return Err(invalid("unexpected fixture application bytes"));
            }
            if samples.len() >= 256 {
                return Err(invalid("fixture packet limit exceeded"));
            }
            let meta = ng_decode::parse_pktap(&packet.data)
                .map_err(|_| invalid("invalid native PKTAP header"))?;
            versions[usize::from(meta.flags & 0x80000 != 0)] += 1;
            live.process(dlt, &packet.data, packet.ts_us, 0);
            let claimed_curl = if p.comm == "curl" {
                Some(p.pid)
            } else if p.ecomm == "curl" {
                Some(p.epid)
            } else {
                None
            };
            samples.push(Sample {
                ts: packet.ts_us,
                native_direction: p.dir,
                out,
                seq: tcp.seq,
                ack: tcp.ack,
                flags: tcp.flags,
                win: tcp.window,
                claimed_curl,
                payload: p.payload.to_owned(),
            });
        }
        let pid = io::stdin()
            .lock()
            .lines()
            .next()
            .transpose()?
            .and_then(|s| s.parse::<i32>().ok())
            .filter(|p| *p > 1)
            .ok_or_else(|| invalid("missing observed child PID"))?;
        if !samples.iter().any(|s| s.out && s.claimed_curl == Some(pid)) {
            return Err(invalid("PKTAP failed to attribute the observed curl child"));
        }
        let syn = |out: bool| {
            samples
                .iter()
                .find(|s| s.out == out && s.flags & 2 != 0)
                .map(|s| s.seq)
                .ok_or_else(|| invalid("incomplete TCP handshake"))
        };
        let base = [syn(true)?, syn(false)?];
        let dirs = [Dir::Out, Dir::In, Dir::Unknown]
            .map(|dir| samples.iter().filter(|s| s.native_direction == dir).count());
        let pairs = observed_pairs(&samples);
        eprintln!(
            "measurement {} {} {} {} {} {} {} {}",
            capture.started().dlt,
            versions[0],
            versions[1],
            dirs[0],
            dirs[1],
            dirs[2],
            pairs,
            live.stats.loopback_filtered
        );
        let start = samples.iter().map(|s| s.ts).min().unwrap();
        let mut out = Vec::new();
        {
            let mut writer = PcapWriter::new(&mut out, 258, 65535)?;
            for s in &samples {
                writer.write_packet(&encode(s, base, pid, start))?;
            }
        }
        io::stdout().lock().write_all(&out)
    }
}
#[cfg(target_os = "macos")]
fn main() -> std::io::Result<()> {
    native::run()
}
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("record_loopback requires macOS");
    std::process::exit(64);
}
