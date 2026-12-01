use ng_parse::Reassembly;
use ng_proto::{Dir, PacketRecord};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};

pub struct Packet {
    pub new_interface: Option<(ng_proto::IfaceKind, String)>,
    pub ts_us: u64,
    pub record: PacketRecord,
    pub comm: String,
}
#[derive(Clone, Copy, Eq, PartialEq, Hash, Debug)]
pub(crate) struct Key {
    pub proto: u8,
    pub local: SocketAddr,
    pub remote: SocketAddr,
}

pub(crate) fn key_for(p: &PacketRecord, local: &std::collections::HashSet<IpAddr>) -> (Key, bool) {
    let src = SocketAddr::new(ng_geo::normalized(p.src), p.sport);
    let dst = SocketAddr::new(ng_geo::normalized(p.dst), p.dport);
    let is_local = |ip: IpAddr| local.contains(&ip) || ip.is_loopback();
    let out = match p.dir {
        Dir::Out => true,
        Dir::In => false,
        Dir::Unknown if is_local(src.ip()) != is_local(dst.ip()) => is_local(src.ip()),
        Dir::Unknown if (src.port() >= 49152) != (dst.port() >= 49152) => src.port() >= 49152,
        Dir::Unknown => src <= dst,
    };
    let (local, remote) = if out { (src, dst) } else { (dst, src) };
    (
        Key {
            proto: p.proto,
            local,
            remote,
        },
        out,
    )
}

// Keep the fields updated together on each tick at the start of the row.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(C)]
pub struct FlowRow {
    pub flow_id: u64,
    pub bytes_up: u64,
    pub bytes_down: u64,
    pub up_bps: f64,
    pub down_bps: f64,
    pub last_seen_us: u64,
    pub first_seen_us: u64,
    pub nat_copy: bool,
    pub app_id: u32,
    pub app: String,
    pub group_key: String,
    pub launched_by: Option<String>,
    pub proto: String,
    pub local_ip: IpAddr,
    pub local_port: u16,
    pub remote_ip: IpAddr,
    pub remote_port: u16,
    pub pkts_up: u64,
    pub pkts_down: u64,
    pub host: Option<String>,
    pub name_source: String,
    pub ech: bool,
    pub pq_kex: bool,
    pub outer_sni: Option<String>,
    pub registrable: Option<String>,
    pub country: Option<String>,
    pub city: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub asn: Option<u32>,
    pub risk: String,
    pub score: u8,
    pub privacy_score: u8,
    pub reasons: Vec<String>,
    pub ended: bool,
    pub confidence: u8,
    pub pid: i32,
    pub tcp_state: String,
    pub rtt_us: Option<u64>,
    pub initiated_locally: Option<bool>,
    pub signing: ng_identity::Signing,
    pub category: String,
    pub location_uncertain: bool,
    pub anycast: bool,
    pub country_level: bool,
    pub dbip: bool,
    pub path: String,
    pub iface: Option<String>,
    pub proxy_app: Option<String>,
    pub proxy_app_id: Option<u32>,
    pub linked_flow_id: Option<u64>,
    pub proxy_leg: bool,
    pub location_accuracy_km: Option<f64>,
    pub rtt_consistency: String,
    pub organization: Option<String>,
    pub team_id: Option<String>,
}
// Mutable access conservatively invalidates published routing hints. The rate
// calculation below touches only counters and can retain the routing revision.
#[repr(C)]
pub(crate) struct TrackedRow {
    identity: u64,
    revision: u64,
    value: FlowRow,
}
impl TrackedRow {
    fn new(value: FlowRow) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            value,
            identity: NEXT.fetch_add(1, Ordering::Relaxed),
            revision: 0,
        }
    }
    pub fn stamp(&self) -> (u64, u64) {
        (self.identity, self.revision)
    }
    pub fn into_inner(self) -> FlowRow {
        self.value
    }
    pub fn update_demo_counters(&mut self, up: u64, now: u64) {
        let row = &mut self.value;
        row.bytes_up += up;
        row.bytes_down += 3 * up;
        row.pkts_up += 1;
        row.pkts_down += 1;
        row.last_seen_us = now;
        row.up_bps = up as f64;
        row.down_bps = 3. * up as f64;
    }
}
impl std::ops::Deref for TrackedRow {
    type Target = FlowRow;
    fn deref(&self) -> &FlowRow {
        &self.value
    }
}
impl std::ops::DerefMut for TrackedRow {
    fn deref_mut(&mut self) -> &mut FlowRow {
        self.revision = self.revision.wrapping_add(1);
        &mut self.value
    }
}
#[repr(C)]
pub(crate) struct Flow {
    pub monitor_process: bool,
    pub idle_timeout_us: u64,
    rate_idle: bool,
    pub closed_at: Option<u64>,
    pub last_tick: u64,
    pub last_up: u64,
    pub last_down: u64,
    pub row: TrackedRow,
    pub syn: Option<(u32, u64, bool)>,
    pub fin: u8,
    pub handshake: Option<Box<Reassembly>>,
    pub quic: Option<Box<ng_parse::QuicInitial>>,
    pub base_seq: Option<u32>,
    pub parse_done: bool,
    pub tls_seen: bool,
    pub ech: bool,
    pub tls_ip: bool,
    pub background: bool,
    pub apple: bool,
    pub anycast: bool,
    pub signing: ng_identity::Signing,
    pub exec_path: Option<String>,
    pub baseline_bytes: u64,
    pub baseline_at: Option<u64>,
}
impl Flow {
    pub fn new(id: u64, key: Key, now: u64, geo: ng_geo::GeoInfo) -> Self {
        let proto = match key.proto {
            6 => "TCP",
            17 => "UDP",
            1 => "ICMP",
            58 => "ICMPv6",
            _ => "OTHER",
        }
        .to_owned();
        let idle_timeout_us = match key.proto {
            6 => 600_000_000,
            17 if key.local.port() == 53 || key.remote.port() == 53 => 10_000_000,
            _ => 60_000_000,
        };
        Self {
            monitor_process: false,
            idle_timeout_us,
            rate_idle: false,
            row: TrackedRow::new(FlowRow {
                flow_id: id,
                app_id: 0,
                app: "Unknown process".into(),
                group_key: "synthetic:unknown".into(),
                launched_by: None,
                proto,
                local_ip: key.local.ip(),
                local_port: key.local.port(),
                remote_ip: key.remote.ip(),
                remote_port: key.remote.port(),
                bytes_up: 0,
                bytes_down: 0,
                pkts_up: 0,
                pkts_down: 0,
                up_bps: 0.,
                down_bps: 0.,
                host: None,
                name_source: "none".into(),
                ech: false,
                pq_kex: false,
                outer_sni: None,
                registrable: None,
                country: geo.country,
                city: geo.city,
                lat: geo.lat,
                lon: geo.lon,
                asn: geo.asn,
                risk: "none".into(),
                score: 0,
                privacy_score: 0,
                reasons: vec![],
                first_seen_us: now,
                last_seen_us: now,
                ended: false,
                confidence: 0,
                pid: 0,
                tcp_state: if key.proto == 6 {
                    "established".into()
                } else {
                    "none".into()
                },
                rtt_us: None,
                initiated_locally: None,
                signing: ng_identity::Signing::Unknown,
                category: "unknown".into(),
                location_uncertain: geo.is_anycast,
                anycast: geo.is_anycast,
                country_level: geo.country_level,
                dbip: geo.dbip,
                location_accuracy_km: geo.accuracy_km,
                organization: geo.organization,
                rtt_consistency: "unchecked".into(),
                path: "unknown".into(),
                nat_copy: false,
                iface: None,
                proxy_app: None,
                proxy_app_id: None,
                linked_flow_id: None,
                proxy_leg: false,
                team_id: None,
            }),
            syn: None,
            fin: 0,
            closed_at: None,
            handshake: None,
            quic: None,
            base_seq: None,
            parse_done: false,
            tls_seen: false,
            ech: false,
            tls_ip: false,
            background: false,
            apple: false,
            anycast: geo.is_anycast,
            signing: ng_identity::Signing::Unknown,
            exec_path: None,
            baseline_bytes: 0,
            baseline_at: None,
            last_tick: now,
            last_up: 0,
            last_down: 0,
        }
    }
    pub fn account(&mut self, p: &PacketRecord, now: u64, out: bool) {
        let r = &mut *self.row;
        r.last_seen_us = r.last_seen_us.max(now);
        if out {
            r.bytes_up = r.bytes_up.saturating_add(p.ip_len.into());
            r.pkts_up += 1;
        } else {
            r.bytes_down = r.bytes_down.saturating_add(p.ip_len.into());
            r.pkts_down += 1;
        }
        if p.proto == 17 && r.initiated_locally.is_none() {
            r.initiated_locally = Some(out);
        }
        let Some(tcp) = p.tcp else { return };
        if tcp.flags & 0x12 == 2 {
            r.initiated_locally = Some(out);
            r.tcp_state = if out { "synSent" } else { "synReceived" }.into();
            if out {
                self.base_seq = Some(tcp.seq.wrapping_add(1));
                if self.syn.is_some_and(|(seq, _, _)| seq == tcp.seq) {
                    if let Some((_, _, repeated)) = &mut self.syn {
                        *repeated = true;
                    }
                } else {
                    self.syn = Some((tcp.seq, now, false));
                }
            }
        }
        if tcp.flags & 0x12 == 0x12 {
            r.tcp_state = "established".into();
            if !out
                && let Some((seq, start, false)) = self.syn
                && tcp.ack == seq.wrapping_add(1)
            {
                r.rtt_us = now.checked_sub(start);
            }
        }
        if tcp.flags & 1 != 0 {
            self.fin |= if out { 1 } else { 2 };
            r.tcp_state = if self.fin == 3 { "closed" } else { "closing" }.into();
        }
        if tcp.flags & 4 != 0 {
            r.tcp_state = "reset".into();
        }
        if tcp.flags & 4 != 0 || self.fin == 3 {
            self.closed_at.get_or_insert(now);
            r.ended = true;
        }
    }
    pub fn check_rtt(&mut self, home: Option<(f64, f64, f64)>) {
        let row = &mut *self.row;
        row.rtt_consistency.clear();
        row.rtt_consistency.push_str("unchecked");
        row.location_uncertain = self.anycast;
        if row.path != "direct" || row.initiated_locally != Some(true) {
            return;
        }
        let (Some((home_lat, home_lon, home_accuracy)), Some(lat), Some(lon), Some(rtt)) =
            (home, row.lat, row.lon, row.rtt_us)
        else {
            return;
        };
        let radians = f64::to_radians;
        let a = (radians(lat - home_lat) / 2.).sin().powi(2)
            + radians(home_lat).cos()
                * radians(lat).cos()
                * (radians(lon - home_lon) / 2.).sin().powi(2);
        let distance = 12742. * a.clamp(0., 1.).sqrt().asin();
        let effective =
            (distance - home_accuracy - row.location_accuracy_km.unwrap_or(500.) - 100.).max(0.);
        let impossible = (rtt as f64) < 9. * effective;
        row.rtt_consistency = if impossible {
            "impossible"
        } else {
            "consistent"
        }
        .into();
        row.location_uncertain |= impossible;
    }
    pub fn name(&mut self, name: String, source: &str) {
        if matches!(source, "sni" | "quicSni")
            && matches!(name.as_str(), "mask.icloud.com" | "mask-h2.icloud.com")
        {
            self.row.path = "privateRelay".into();
        }
        if source == "proxyRequest" {
            self.row.path = "proxy".into();
        }
        let priority = |s: &str| match s {
            "proxyRequest" => 4,
            "sni" | "quicSni" => 3,
            "httpHost" => 2,
            "dns" => 1,
            _ => 0,
        };
        if priority(source) >= priority(&self.row.name_source) {
            self.row.registrable = ng_intel::registrable(&name);
            self.row.host = Some(name);
            self.row.name_source = source.into();
        }
    }
    pub fn next_maintenance_us(&self) -> u64 {
        if !self.rate_idle {
            return 0;
        }
        let mut wake = self.row.last_seen_us.saturating_add(self.idle_timeout_us);
        if let Some(closed) = self.closed_at {
            wake = wake.min(closed.saturating_add(5_000_000));
        }
        if self.handshake.is_some() || self.quic.is_some() {
            wake = wake.min(self.row.first_seen_us.saturating_add(2_000_001));
        }
        wake
    }
    pub fn rates(&mut self, now: u64, previous: u64, common: (f64, f64)) {
        // An idle flow already has zero rates. Leave its row untouched until
        // traffic returns, then resume from the most recent engine tick.
        let r = &mut self.row.value;
        let unchanged = r.bytes_up == self.last_up && r.bytes_down == self.last_down;
        if self.rate_idle && unchanged && r.up_bps == 0. && r.down_bps == 0. {
            return;
        }
        let (dt, alpha) = if self.rate_idle || self.last_tick == previous {
            common
        } else {
            rate_step(now.saturating_sub(self.last_tick))
        };
        if dt <= 0. {
            return;
        }
        if unchanged {
            r.up_bps += alpha * (0. - r.up_bps);
            r.down_bps += alpha * (0. - r.down_bps);
        } else {
            r.up_bps += alpha * ((r.bytes_up - self.last_up) as f64 / dt - r.up_bps);
            r.down_bps += alpha * ((r.bytes_down - self.last_down) as f64 / dt - r.down_bps);
            self.last_up = r.bytes_up;
            self.last_down = r.bytes_down;
        }
        if now.saturating_sub(r.last_seen_us) > 3_000_000 {
            if r.up_bps < 1. {
                r.up_bps = 0.;
            }
            if r.down_bps < 1. {
                r.down_bps = 0.;
            }
        }
        self.rate_idle = r.up_bps == 0. && r.down_bps == 0.;
        self.last_tick = now;
    }
}

/// Most flows use the same elapsed time between engine ticks.
pub(crate) fn rate_step(elapsed_us: u64) -> (f64, f64) {
    let dt = elapsed_us as f64 / 1e6;
    (dt, 1. - (-dt).exp())
}
