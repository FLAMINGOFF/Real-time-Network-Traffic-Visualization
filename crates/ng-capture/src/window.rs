use ng_decode::{Decoded, Decoder};
use ng_proto::{
    CaptureConfig, Dir, HelperStats, LoopbackMode, PKT_LOOPBACK, PKT_PAYLOAD_TRUNCATED,
    PacketRecord, TcpMeta,
};
use std::{
    collections::{BTreeSet, HashMap},
    hash::{BuildHasher, RandomState},
    net::{IpAddr, SocketAddr},
};
type Key = (u8, SocketAddr, SocketAddr);
const IDLE_US: u64 = 120_000_000;
const MAX_FLOWS: usize = 131_072;

// On Darwin a lo0 packet can be tapped at both ends. Consume one matching
// outgoing observation per incoming copy. Keep singleton and late observations.
#[derive(Default)]
struct LoopbackCopies {
    hash: RandomState,
    recent: [Option<(u64, u64)>; 32],
    next: usize,
}
impl LoopbackCopies {
    fn keep(&mut self, tap: &ng_decode::Pktap<'_>, ip: &[u8], time: u64) -> bool {
        if tap.iface != "lo0" || !matches!(tap.flags & 3, 1 | 2) {
            return true;
        }
        let id = self.hash.hash_one(ip);
        if tap.flags & 3 == 2 {
            self.recent[self.next] = Some((id, time));
            self.next = (self.next + 1) % self.recent.len();
            return true;
        }
        for entry in &mut self.recent {
            if entry.is_some_and(|(key, last)| {
                key == id && time.checked_sub(last).is_some_and(|age| age <= 2_000)
            }) {
                *entry = None;
                return false;
            }
        }
        true
    }
}
struct Window {
    client: Option<SocketAddr>,
    bytes: [usize; 2],
    datagrams: [u8; 2],
    last: u64,
}
pub struct PacketProcessor {
    decoder: Decoder,
    loopback_copies: LoopbackCopies,
    config: CaptureConfig,
    windows: HashMap<Key, Window>,
    recent: BTreeSet<(u64, Key)>,
    pub stats: HelperStats,
    pub last_process: Option<ng_proto::PktapProc>,
    pub local_addrs: Vec<IpAddr>,
}
impl PacketProcessor {
    pub fn new(config: CaptureConfig) -> Self {
        Self {
            decoder: Decoder::default(),
            loopback_copies: LoopbackCopies::default(),
            config,
            windows: HashMap::new(),
            recent: BTreeSet::new(),
            stats: Default::default(),
            last_process: None,
            local_addrs: Vec::new(),
        }
    }
    pub fn process<'a>(
        &mut self,
        link: impl Into<ng_decode::CaptureLink<'a>>,
        frame: &'a [u8],
        ts_us: u64,
        iface: u16,
    ) -> Option<PacketRecord> {
        let p = match self.decoder.decode_if(link, frame, ts_us, |tap, ip| {
            self.loopback_copies.keep(tap, ip, ts_us)
        }) {
            Ok(Some(p)) => p,
            Ok(None) => {
                self.stats.loopback_filtered += 1;
                return None;
            }
            Err(ng_decode::DecodeError::OrphanFragment) => {
                self.stats.orphan_fragments += 1;
                return None;
            }
            Err(ng_decode::DecodeError::Unsupported) => {
                self.stats.unsupported_dlt += 1;
                return None;
            }
            Err(_) => {
                self.stats.pktap_malformed += 1;
                return None;
            }
        };
        self.record(p, ts_us, iface)
    }
    fn record(&mut self, p: Decoded<'_>, ts_us: u64, iface: u16) -> Option<PacketRecord> {
        let src = SocketAddr::new(p.src, p.sport);
        let dst = SocketAddr::new(p.dst, p.dport);
        let loopback = p.flags & PKT_LOOPBACK != 0;
        if loopback && self.config.loopback == LoopbackMode::Off {
            self.stats.loopback_filtered += 1;
            return None;
        }
        let dir = match p.dir {
            ng_decode::Dir::In => Dir::In,
            ng_decode::Dir::Out => Dir::Out,
            ng_decode::Dir::Unknown => Dir::Unknown,
        };
        let key = (p.proto, src.min(dst), src.max(dst));
        let index = usize::from(src > dst);
        let mut size = 0;
        let dns = p.sport == 53 || p.dport == 53;
        while let Some(&(last, old)) = self.recent.first() {
            if ts_us.saturating_sub(last) < IDLE_US
                && (self.windows.len() < MAX_FLOWS || self.windows.contains_key(&key))
            {
                break;
            }
            self.recent.pop_first();
            self.windows.remove(&old);
            self.stats.flow_table_evictions += 1;
        }
        if matches!(p.proto, 6 | 17)
            && p.sport != 5353
            && p.dport != 5353
            && p.flags & ng_proto::PKT_FRAG_TAIL == 0
        {
            let initial_client = if src.port() >= 49152 && src.port() > dst.port() {
                Some(src)
            } else if dst.port() >= 49152 && dst.port() > src.port() {
                Some(dst)
            } else {
                None
            };
            let entry = self.windows.entry(key).or_insert(Window {
                client: initial_client,
                bytes: [0; 2],
                datagrams: [0; 2],
                last: ts_us,
            });
            self.recent.remove(&(entry.last, key));
            entry.last = ts_us.max(entry.last);
            self.recent.insert((entry.last, key));
            let scale = usize::from(self.config.payload_scale.clamp(1, 4));
            if let Some(tcp) = p.tcp {
                if tcp.flags & 0x02 != 0 {
                    entry.client = Some(if tcp.flags & 0x10 != 0 { dst } else { src });
                }
                let limit = if dns {
                    16384
                } else if entry.client == Some(src) {
                    if loopback { 1024 } else { 8192 }
                } else {
                    0
                };
                let per_packet = if loopback && !dns { 1024 } else { 4096 };
                size = p
                    .payload
                    .len()
                    .min(per_packet * scale)
                    .min((limit * scale).saturating_sub(entry.bytes[index]));
                entry.bytes[index] += size;
            } else if p.proto == 17 {
                if dns {
                    size = p.payload.len().min(4096 * scale);
                } else {
                    let outgoing =
                        dir == Dir::Out || dir == Dir::Unknown && self.local_addrs.contains(&p.src);
                    let incoming =
                        dir == Dir::In || dir == Dir::Unknown && self.local_addrs.contains(&p.dst);
                    let max = if outgoing {
                        4
                    } else if incoming {
                        2
                    } else {
                        0
                    };
                    if !loopback && usize::from(entry.datagrams[index]) < max * scale {
                        size = p.payload.len().min(2048 * scale);
                    }
                    entry.datagrams[index] = entry.datagrams[index].saturating_add(1);
                }
            }
        }
        if loopback
            && self.config.loopback == LoopbackMode::Control
            && !(dns
                || size > 0
                || p.tcp.is_some_and(|t| t.flags & 7 != 0)
                || [p.sport, p.dport]
                    .iter()
                    .any(|port| self.config.loopback_ports.contains(port)))
        {
            self.stats.loopback_filtered += 1;
            return None;
        }
        self.stats.flow_table_len = self.windows.len() as u32;
        if p.pid == 0 && p.epid == 0 {
            self.last_process = None;
        } else if self.last_process.as_ref().is_none_or(|known| {
            known.pid != p.pid
                || known.epid != p.epid
                || known.comm != p.comm
                || known.ecomm != p.ecomm
        }) {
            self.last_process = Some(ng_proto::PktapProc {
                pid: p.pid,
                epid: p.epid,
                comm: p.comm.to_owned(),
                ecomm: p.ecomm.to_owned(),
            });
        }
        Some(PacketRecord {
            ts_off_us: 0,
            iface,
            dir,
            proto: p.proto,
            src: p.src,
            dst: p.dst,
            sport: p.sport,
            dport: p.dport,
            ip_len: p.ip_len,
            l4_len: p.l4_len,
            tcp: p.tcp.map(|t| TcpMeta {
                flags: t.flags,
                seq: t.seq,
                ack: t.ack,
                window: t.window,
            }),
            pid: p.pid,
            epid: p.epid,
            flags: p.flags
                | if size > 0 && size < p.l4_len as usize {
                    PKT_PAYLOAD_TRUNCATED
                } else {
                    0
                },
            payload: (size > 0).then(|| p.payload[..size].to_vec().into()),
        })
    }
}
