//! Offline, packet-clock driven flow accounting shared by the GUI and CLI.
#![forbid(unsafe_code)]
mod demo;
mod export;
mod model;
mod query;
mod rules;
mod source;
mod store;
mod trackers;

use model::{Flow, Key, key_for};
use ng_geo::GeoDb;
use ng_identity::Process;
use ng_parse::{Parsed, Reassembly};
use ng_proto::{PKT_PAYLOAD_SHED, PKT_PAYLOAD_TRUNCATED, PKT_PROC_DELEGATED, SocketEntry};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;

pub use model::{FlowRow, Packet};
pub use ng_decode::PcapWriter;
pub use ng_geo::install_maxmind_archive;
pub use source::{ReplayEvent, ReplaySource};
pub fn packet_process_ids(frame: &[u8]) -> Option<(i32, i32)> {
    ng_decode::parse_pktap(frame).ok().map(|h| (h.pid, h.epid))
}
pub use ng_proto;
#[cfg(all(target_os = "macos", feature = "direct-capture"))]
pub use {ng_capture, ng_procinfo};

const MAX_FLOWS: usize = 200_000;
const MAX_WINDOWS: usize = 2048;
const DAY: u64 = 86_400_000_000;
type DnsKey = (u16, SocketAddr, SocketAddr);
type SocketChunk = (u64, u16, BTreeMap<u16, Vec<SocketEntry>>);
type Snapshots = VecDeque<(u64, u64, Vec<u64>)>;

pub struct Engine {
    flows: HashMap<Key, Flow>,
    by_id: BTreeMap<u64, Key>,
    next_id: u64,
    apps: BTreeMap<String, u32>,
    locals: HashSet<IpAddr>,
    procs: HashMap<i32, Process>,
    sockets: HashMap<Key, i32>,
    ports: HashMap<(u8, u16), Vec<SocketEntry>>,
    chunks: Option<SocketChunk>,
    pending_dns: HashMap<DnsKey, (String, u64)>,
    names: HashMap<IpAddr, (String, u64)>,
    windows: usize,
    now: u64,
    start: u64,
    last_tick: u64,
    total_up: u64,
    total_down: u64,
    evicted: u64,
    packets: u64,
    geo: GeoDb,
    geo_paths: Option<(std::path::PathBuf, Option<std::path::PathBuf>)>,
    source: String,
    status: String,
    lists: trackers::Trackers,
    settings: Value,
    watch: BTreeSet<String>,
    trust: Vec<rules::TrustRule>,
    next_rule: u64,
    alerts: BTreeMap<String, Value>,
    next_alert: u64,
    store: Option<store::Store>,
    history_error: bool,
    activity: VecDeque<Value>,
    last_second: u64,
    snapshots: RefCell<Snapshots>,
    next_snapshot: Cell<u64>,
    demo_seq: u64,
    stress_keys: Vec<Key>,
    focus: Option<u32>,
    hidden: HashSet<u32>,
    search: String,
}
impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}
impl Engine {
    pub fn new() -> Self {
        Self {
            flows: HashMap::new(),
            by_id: BTreeMap::new(),
            next_id: 1,
            apps: BTreeMap::new(),
            locals: HashSet::new(),
            procs: HashMap::new(),
            sockets: HashMap::new(),
            ports: HashMap::new(),
            chunks: None,
            pending_dns: HashMap::new(),
            names: HashMap::new(),
            windows: 0,
            now: 0,
            start: 0,
            last_tick: 0,
            total_up: 0,
            total_down: 0,
            evicted: 0,
            packets: 0,
            geo: GeoDb::default(),
            geo_paths: None,
            source: "synthetic".into(),
            status: "running".into(),
            lists: trackers::Trackers::default(),
            settings: json!({"retentionDays":7,"recordHostnames":true,"sensitivity":"standard","watchCountries":[]}),
            watch: BTreeSet::new(),
            trust: vec![],
            next_rule: 1,
            alerts: BTreeMap::new(),
            next_alert: 1,
            store: None,
            history_error: false,
            activity: VecDeque::new(),
            last_second: 0,
            snapshots: RefCell::default(),
            next_snapshot: Cell::new(1),
            demo_seq: 0,
            stress_keys: Vec::new(),
            focus: None,
            hidden: HashSet::new(),
            search: String::new(),
        }
    }
    pub fn set_source(&mut self, kind: &str, status: &str) {
        self.source = kind.to_owned();
        self.status = status.to_owned();
    }
    pub fn set_local_addresses(&mut self, addrs: impl IntoIterator<Item = IpAddr>) {
        self.locals = addrs.into_iter().map(ng_geo::normalized).collect();
    }
    pub fn load_geo(&mut self, dir: &Path, fallback: Option<&Path>) -> Result<(), String> {
        self.geo = GeoDb::open(dir, fallback)?;
        self.geo_paths = Some((dir.to_path_buf(), fallback.map(Path::to_path_buf)));
        for f in self.flows.values_mut() {
            let g = self.geo.lookup(f.row.remote_ip, "en");
            f.row.country = g.country;
            f.row.city = g.city;
            f.row.lat = g.lat;
            f.row.lon = g.lon;
            f.row.asn = g.asn;
        }
        Ok(())
    }
    pub fn open_store(&mut self, dir: &Path) -> Result<(), String> {
        let store = store::Store::open(dir)?;
        let (id, apps) = store.identities()?;
        self.next_id = self.next_id.max(id);
        self.apps.extend(apps);
        if let Some(value) = store.read_pref("settings")? {
            self.settings = value;
        }
        self.watch = query::watch_countries(&self.settings);
        if let Some(value) = store.read_pref("trust")? {
            self.trust = serde_json::from_value(value).map_err(|e| e.to_string())?;
        }
        self.next_rule = self.trust.iter().map(|t| t.rule_id).max().unwrap_or(0) + 1;
        if let Some(value) = store.read_pref("trackers")? {
            self.lists = serde_json::from_value(value).map_err(|e| e.to_string())?;
        }
        self.store = Some(store);
        Ok(())
    }
    pub fn flow_rows(&self) -> Vec<FlowRow> {
        self.by_id
            .values()
            .filter_map(|k| self.flows.get(k))
            .map(|f| f.row.clone())
            .collect()
    }
    pub fn now_us(&self) -> u64 {
        self.now
    }
    pub fn render_rows(&self) -> impl Iterator<Item = &FlowRow> {
        self.by_id
            .values()
            .filter_map(|k| self.flows.get(k))
            .map(|f| &f.row)
            .filter(|r| {
                !r.ended
                    && !self.hidden.contains(&r.app_id)
                    && self.focus.is_none_or(|id| id == r.app_id)
                    && (self.search.is_empty()
                        || r.app.to_lowercase().contains(&self.search)
                        || r.host.as_deref().unwrap_or("").contains(&self.search)
                        || r.remote_ip.to_string().contains(&self.search))
            })
    }
    fn retire(&mut self, key: &Key) {
        if let Some(f) = self.flows.remove(key) {
            self.by_id.remove(&f.row.flow_id);
            self.windows -= usize::from(f.handshake.is_some());
            self.windows -= usize::from(f.quic.is_some());
            if let Some(s) = &mut self.store
                && let Err(_) = s.save(&f.row, &self.settings)
            {
                self.history_error = true;
            }
        }
    }
    fn app_id(&mut self, key: &str) -> u32 {
        if let Some(id) = self.apps.get(key) {
            return *id;
        }
        let id = self
            .apps
            .values()
            .max()
            .copied()
            .unwrap_or(0)
            .saturating_add(1);
        self.apps.insert(key.into(), id);
        id
    }
    fn assign(&mut self, key: Key, pid: i32, comm: &str, confidence: u8) {
        let identity = ng_identity::resolve(pid, &self.procs, comm);
        let app_id = self.app_id(&identity.key);
        let f = self.flows.get_mut(&key).expect("existing flow");
        f.row.pid = pid;
        f.row.confidence = confidence;
        f.row.app_id = app_id;
        f.row.app = identity.name;
        f.row.group_key = identity.key;
        f.row.launched_by = identity.launched_by;
        f.background = identity.background;
        f.apple = identity.apple_signed;
    }
    fn socket_for(&self, key: Key) -> Option<(i32, u8)> {
        if let Some(pid) = self.sockets.get(&key) {
            return Some((*pid, 90));
        }
        if key.proto != 17 {
            return None;
        }
        let mut matches = self
            .ports
            .get(&(key.proto, key.local.port()))?
            .iter()
            .filter(|s| s.local.ip().is_unspecified() || s.local.ip() == key.local.ip());
        let first = matches.next()?.pid;
        let mut pid = first;
        let mut shared = false;
        for sock in matches {
            shared |= sock.pid != first;
            if self.procs.get(&sock.pid).map(|p| p.start_us)
                > self.procs.get(&pid).map(|p| p.start_us)
            {
                pid = sock.pid;
            }
        }
        Some((pid, if shared { 40 } else { 70 }))
    }
    fn observe_dns(&mut self, packet: &Packet) {
        let p = &packet.record;
        let Some(payload) = p.payload.as_deref() else {
            return;
        };
        let Some(msg) = ng_parse::dns_message(payload) else {
            return;
        };
        let src = SocketAddr::new(p.src, p.sport);
        let dst = SocketAddr::new(p.dst, p.dport);
        if !msg.response {
            if self.pending_dns.len() < 10_000 {
                self.pending_dns
                    .insert((msg.id, src, dst), (msg.question, packet.ts_us));
            }
            return;
        }
        let matched = self
            .pending_dns
            .remove(&(msg.id, dst, src))
            .is_some_and(|(name, t)| {
                name == msg.question && packet.ts_us.saturating_sub(t) <= 10_000_000
            });
        if !matched && packet.ts_us.saturating_sub(self.start) > 10_000_000 {
            return;
        }
        for (ip, ttl) in msg.addresses {
            let ip = ng_geo::normalized(ip);
            if self.names.len() < 100_000 || self.names.contains_key(&ip) {
                self.names.insert(
                    ip,
                    (
                        msg.question.clone(),
                        packet
                            .ts_us
                            .saturating_add(u64::from(ttl.clamp(3600, 86400)) * 1_000_000),
                    ),
                );
            }
        }
    }
    pub fn ingest(&mut self, packet: Packet) {
        let now = packet.ts_us;
        if self.packets == 0 {
            self.start = now;
            self.last_tick = now;
            self.last_second = now / 1_000_000;
        }
        self.now = self.now.max(now);
        self.packets += 1;
        let p = &packet.record;
        if p.proto == 17 && (p.sport == 53 || p.dport == 53) {
            self.observe_dns(&packet);
        }
        let (key, out) = key_for(p, &self.locals);
        if p.tcp.is_some_and(|tcp| tcp.flags & 0x12 == 2)
            && self.flows.get(&key).is_some_and(|f| f.closed_at.is_some())
        {
            self.retire(&key);
        }
        if !self.flows.contains_key(&key) {
            if self.flows.len() >= MAX_FLOWS
                && let Some(oldest) = self.by_id.first_key_value().map(|(_, key)| *key)
            {
                self.retire(&oldest);
                self.evicted += 1;
            }
            let id = self.next_id;
            self.next_id += 1;
            let mut f = Flow::new(id, key, now, self.geo.lookup(key.remote.ip(), "en"));
            if let Some((name, expires)) = self.names.get(&key.remote.ip())
                && *expires >= now
            {
                f.name(name.clone(), "dns");
            }
            self.by_id.insert(id, key);
            self.flows.insert(key, f);
        }
        let f = &self.flows[&key];
        let pid = if p.flags & PKT_PROC_DELEGATED != 0 && p.epid > 0 {
            p.epid
        } else {
            p.pid
        };
        if pid > 0 && (f.row.confidence < 95 || (out && f.row.pid != pid)) {
            self.assign(key, pid, &packet.comm, 95);
        } else if f.row.confidence < 90
            && let Some((pid, conf)) = self.socket_for(key)
            && conf >= f.row.confidence
        {
            self.assign(key, pid, "", conf);
        } else if f.row.app_id == 0 {
            self.assign(key, 0, "", 0);
        }
        let f = self.flows.get_mut(&key).expect("inserted flow");
        f.account(p, now, out);
        if p.proto == 17
            && out
            && !f.parse_done
            && let Some(bytes) = p.payload.as_deref()
            && bytes.first().is_some_and(|b| b & 0xc0 == 0xc0)
            && (f.quic.is_some() || self.windows < MAX_WINDOWS)
        {
            if f.quic.is_none() {
                f.quic = Some(ng_parse::QuicInitial::default());
                self.windows += 1;
            }
            match f.quic.as_mut().unwrap().push(bytes) {
                Parsed::Done(info) => {
                    f.tls_seen = true;
                    f.ech = info.ech;
                    f.parse_done = true;
                    if let Some(host) = info.sni {
                        f.tls_ip = host.parse::<IpAddr>().is_ok();
                        if !info.ech || f.row.host.is_none() || f.row.host.as_deref() == Some(&host)
                        {
                            f.name(host, "quicSni");
                        }
                    }
                }
                Parsed::Invalid => f.parse_done = true,
                Parsed::NeedMore => {}
            }
            if f.parse_done && f.quic.take().is_some() {
                self.windows -= 1;
            }
        }
        if out {
            self.total_up = self.total_up.saturating_add(p.ip_len.into());
        } else {
            self.total_down = self.total_down.saturating_add(p.ip_len.into());
        }
        if !f.parse_done
            && out
            && let (Some(tcp), Some(bytes)) = (p.tcp, p.payload.as_deref())
            && !bytes.is_empty()
        {
            if f.handshake.is_none() && self.windows < MAX_WINDOWS {
                f.handshake = Some(f.base_seq.map(Reassembly::starting_at).unwrap_or_default());
                self.windows += 1;
            }
            let window = f
                .handshake
                .as_mut()
                .and_then(|w| w.push(tcp.seq.wrapping_add(u32::from(tcp.flags & 2 != 0)), bytes));
            let mut name = None;
            match window {
                Some([]) => {}
                Some(prefix) if prefix[0] == 22 => match ng_parse::client_hello(prefix) {
                    Parsed::Done(tls) => {
                        f.tls_seen = true;
                        f.ech = tls.ech;
                        f.parse_done = true;
                        f.tls_ip = tls
                            .sni
                            .as_deref()
                            .is_some_and(|h| h.parse::<IpAddr>().is_ok());
                        if !tls.ech || f.row.host.is_none() || f.row.host == tls.sni {
                            name = tls.sni.map(|n| (n, "sni"));
                        }
                    }
                    Parsed::Invalid => f.parse_done = true,
                    Parsed::NeedMore => {}
                },
                Some(prefix) if prefix[0].is_ascii_uppercase() => match ng_parse::http_host(prefix)
                {
                    Parsed::Done(h) => {
                        name = Some((h.host, if h.proxy { "proxyRequest" } else { "httpHost" }));
                        f.parse_done = true;
                    }
                    Parsed::Invalid => f.parse_done = true,
                    Parsed::NeedMore => {}
                },
                _ => f.parse_done = true,
            }
            if let Some((host, source)) = name {
                f.name(host, source);
            }
            f.parse_done |= p.flags & (PKT_PAYLOAD_TRUNCATED | PKT_PAYLOAD_SHED) != 0;
            if f.parse_done && f.handshake.take().is_some() {
                self.windows -= 1;
            }
        }
        if now.saturating_sub(self.last_tick) >= 100_000 {
            self.advance(now);
        }
    }
    pub fn advance(&mut self, now: u64) {
        self.now = self.now.max(now);
        let now = self.now;
        if now < self.last_tick {
            return;
        }
        let second = now / 1_000_000;
        let sample = second > self.last_second;
        self.last_tick = now;
        let mut retired = vec![];
        let mut total = [0.; 2];
        let policy = rules::Policy {
            lists: &self.lists,
            trust: &self.trust,
            sensitivity: self.settings["sensitivity"].as_str().unwrap_or("standard"),
            watch: &self.watch,
            learning: now.saturating_sub(self.start) < 7 * DAY,
        };
        for (key, f) in &mut self.flows {
            f.rates(now);
            total[0] += f.row.up_bps;
            total[1] += f.row.down_bps;
            let idle = now.saturating_sub(f.row.last_seen_us);
            if now.saturating_sub(f.row.first_seen_us) > 2_000_000 && f.handshake.take().is_some() {
                self.windows -= 1;
                f.parse_done = true;
            }
            if now.saturating_sub(f.row.first_seen_us) > 2_000_000 && f.quic.take().is_some() {
                self.windows -= 1;
                f.parse_done = true;
            }
            if f.row.name_source == "none"
                && let Some((name, expiry)) = self.names.get(&key.remote.ip())
                && *expiry >= now
            {
                f.name(name.clone(), "dns");
            }
            rules::evaluate(f, &policy);
            for (category, score) in [("security", f.row.score), ("privacy", f.row.privacy_score)] {
                let risk = rules::level(score, policy.sensitivity);
                if risk == "none" {
                    continue;
                }
                let k = format!(
                    "{category}|{}|{}|{}",
                    f.row.group_key,
                    f.row.registrable.as_deref().unwrap_or(""),
                    if f.row.registrable.is_none() {
                        f.row.remote_ip.to_string()
                    } else {
                        String::new()
                    }
                );
                if let Some(a) = self.alerts.get_mut(&k) {
                    a["lastSeenUs"] = json!(f.row.last_seen_us);
                    continue;
                }
                if self.alerts.len() < 10_000 {
                    self.alerts.insert(k,json!({"alertId":self.next_alert,"appId":f.row.app_id,"app":f.row.app,"host":f.row.host,"remoteIp":f.row.remote_ip,"country":f.row.country,"category":category,"risk":risk,"score":score,"reasons":f.row.reasons,"status":"new","firstSeenUs":f.row.first_seen_us,"lastSeenUs":f.row.last_seen_us,"flowId":f.row.flow_id}));
                    self.next_alert += 1;
                }
            }
            let timeout = if key.proto == 6 {
                600_000_000
            } else if key.proto == 17 && (key.local.port() == 53 || key.remote.port() == 53) {
                10_000_000
            } else {
                60_000_000
            };
            if idle >= timeout
                || f.closed_at
                    .is_some_and(|t| now.saturating_sub(t) >= 5_000_000)
            {
                retired.push(*key);
            }
        }
        for key in retired {
            self.retire(&key);
        }
        if sample {
            self.last_second = second;
            self.activity
                .push_back(json!({"tsUs":now,"up":total[0],"down":total[1]}));
            if self.activity.len() > 3600 {
                self.activity.pop_front();
            }
            self.pending_dns
                .retain(|_, (_, t)| now.saturating_sub(*t) <= 10_000_000);
            self.names.retain(|_, (_, t)| *t >= now);
        }
    }
}
