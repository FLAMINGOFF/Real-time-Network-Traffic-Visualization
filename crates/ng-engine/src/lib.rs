//! Offline, packet-clock driven flow accounting shared by the GUI and CLI.
#![forbid(unsafe_code)]
mod accounting;
mod baseline;
mod demo;
mod export;
mod latency;
mod model;
#[cfg(test)]
mod network_tests;
mod pages;
mod proxy;
mod query;
#[cfg(test)]
mod rule_tests;
mod rules;
mod source;
mod store;
mod trackers;

use indexmap::IndexMap;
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
pub use ng_geo::{AddrClass, classify, install_maxmind_archive, record_update_failure};
pub use ng_identity::Signing;
pub use source::{ReplayEvent, ReplaySource};
pub fn packet_process_ids(frame: &[u8]) -> Option<(i32, i32)> {
    ng_decode::parse_pktap(frame).ok().map(|h| (h.pid, h.epid))
}
pub use ng_proto;
#[cfg(all(target_os = "macos", feature = "direct-capture"))]
pub use {ng_capture, ng_procinfo};

const MAX_FLOWS: usize = 200_000;
const MAX_WINDOWS: usize = 2048;
// Adjacent quiet flows can sleep together until their earliest maintenance deadline.
const TICK_BLOCK: usize = 64;
const DAY: u64 = 86_400_000_000;
type MinuteBatch = BTreeMap<(u64, u32, String), [u64; 3]>;
type DnsKey = (u16, SocketAddr, SocketAddr);
type SocketChunk = (u64, u16, BTreeMap<u16, Vec<SocketEntry>>);
type Snapshots = VecDeque<pages::Snapshot>;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct AppAppearance {
    color: Option<u32>,
    hidden: bool,
}
pub struct Engine {
    flows: IndexMap<Key, Flow>,
    rows_in_id_order: bool,
    block_wake_us: Vec<u64>,
    by_id: BTreeMap<u64, Key>,
    next_id: u64,
    apps: BTreeMap<String, u32>,
    locals: HashSet<IpAddr>,
    interfaces: HashMap<u16, ng_proto::IfaceKind>,
    iface_names: HashMap<u16, String>,
    bridges: HashMap<(u8, SocketAddr), u64>,
    pending_nat: HashMap<Key, accounting::Pending>,
    nat_copy_bytes: u64,
    home: Option<(f64, f64, f64)>,
    home_country: Option<String>,
    procs: HashMap<i32, Process>,
    #[cfg(target_os = "macos")]
    signatures: Option<ng_identity::SignatureCache>,
    running: HashMap<i32, bool>,
    sockets: HashMap<Key, i32>,
    proxy_pending: BTreeMap<u64, (Key, String, u16, u64)>,
    proxy_listeners: HashMap<u16, i32>,
    ports: HashMap<(u8, u16), Vec<SocketEntry>>,
    chunks: Option<SocketChunk>,
    pending_dns: HashMap<DnsKey, (String, u64)>,
    dns_streams: HashMap<(SocketAddr, SocketAddr), (Reassembly, usize, u64)>,
    names: HashMap<IpAddr, (String, u64)>,
    dns_answers_changed: bool,
    windows: usize,
    now: u64,
    start: u64,
    last_tick: u64,
    eval_cursor: u64,
    total_up: u64,
    total_down: u64,
    evicted: u64,
    packets: u64,
    latency: latency::BatchLatency,
    geo: GeoDb,
    locale: String,
    selection: Option<(String, u64)>,
    geo_paths: Option<(std::path::PathBuf, Option<std::path::PathBuf>)>,
    source: String,
    status: String,
    lists: trackers::Trackers,
    settings: Value,
    watch: BTreeSet<String>,
    baseline: baseline::Baseline,
    idle_secs: u64,
    upload: HashMap<u32, VecDeque<(u64, u64)>>,
    last_flush: u64,
    last_prune: Option<u64>,
    last_write: Option<u64>,
    retired_rows: Vec<FlowRow>,
    last_vacuum: Option<u64>,
    minutes: MinuteBatch,
    rare: BTreeSet<String>,
    rare_day: Option<u64>,
    trust: Vec<rules::TrustRule>,
    next_rule: u64,
    alerts: BTreeMap<String, Value>,
    alerts_dirty: bool,
    alert_changes: Option<BTreeMap<String, bool>>,
    next_alert: u64,
    store: Option<store::Store>,
    history_error: bool,
    helper_stats: Value,
    capture_info: Value,
    activity: VecDeque<Value>,
    last_second: u64,
    snapshots: RefCell<Snapshots>,
    next_snapshot: Cell<u64>,
    demo_seq: u64,
    stress_keys: Vec<Key>,
    focus: Option<u32>,
    hidden: HashSet<u32>,
    colors: HashMap<u32, u32>,
    appearance: BTreeMap<String, AppAppearance>,
    search: String,
    window: u8,
}
impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}
impl Engine {
    pub fn new() -> Self {
        Self {
            flows: IndexMap::new(),
            rows_in_id_order: true,
            block_wake_us: Vec::new(),
            by_id: BTreeMap::new(),
            next_id: 1,
            apps: BTreeMap::new(),
            locals: HashSet::new(),
            interfaces: HashMap::new(),
            iface_names: HashMap::new(),
            bridges: HashMap::new(),
            pending_nat: HashMap::new(),
            nat_copy_bytes: 0,
            home: None,
            home_country: None,
            procs: HashMap::new(),
            #[cfg(target_os = "macos")]
            signatures: None,
            running: HashMap::new(),
            sockets: HashMap::new(),
            ports: HashMap::new(),
            proxy_pending: BTreeMap::new(),
            proxy_listeners: HashMap::new(),
            chunks: None,
            pending_dns: HashMap::new(),
            dns_streams: HashMap::new(),
            names: HashMap::new(),
            dns_answers_changed: false,
            windows: 0,
            now: 0,
            start: 0,
            last_tick: 0,
            eval_cursor: 0,
            total_up: 0,
            total_down: 0,
            evicted: 0,
            packets: 0,
            latency: Default::default(),
            geo: GeoDb::default(),
            locale: "en".into(),
            selection: None,
            geo_paths: None,
            source: "synthetic".into(),
            status: "running".into(),
            lists: trackers::Trackers::default(),
            settings: json!({"retentionDays":7,"recordHostnames":true,"sensitivity":"standard","watchlistCountries":[],"extraBrowsers":[],"showLan":false,"notificationsEnabled":false,"mergeProxyTraffic":true,"loopbackCapture":true,"interfaces":"all","homeCityId":null}),
            watch: BTreeSet::new(),
            baseline: baseline::Baseline::default(),
            idle_secs: 0,
            upload: HashMap::new(),
            last_flush: 0,
            last_prune: None,
            last_write: None,
            retired_rows: Vec::new(),
            last_vacuum: None,
            minutes: MinuteBatch::new(),
            rare: BTreeSet::new(),
            rare_day: None,
            trust: vec![],
            next_rule: 1,
            alerts: BTreeMap::new(),
            alerts_dirty: false,
            alert_changes: None,
            next_alert: 1,
            store: None,
            history_error: false,
            helper_stats: Value::Null,
            capture_info: Value::Null,
            activity: VecDeque::new(),
            last_second: 0,
            snapshots: RefCell::default(),
            next_snapshot: Cell::new(1),
            demo_seq: 0,
            stress_keys: Vec::new(),
            focus: None,
            hidden: HashSet::new(),
            colors: HashMap::new(),
            appearance: BTreeMap::new(),
            search: String::new(),
            window: 0,
        }
    }
    pub fn set_source(&mut self, kind: &str, status: &str) {
        if self.source != kind {
            self.latency = Default::default();
        }
        if matches!(kind, "pcap" | "pcapFile") && status == "finished" {
            self.settle_pending_nat(self.now, true);
        }
        self.source = kind.to_owned();
        self.status = status.to_owned();
    }
    pub fn set_locale(&mut self, locale: &str) {
        let locale = locale.replace('_', "-");
        self.locale = if locale.starts_with("zh") {
            "zh-CN".into()
        } else {
            locale
                .split('-')
                .next()
                .filter(|v| v.len() <= 12 && v.bytes().all(|b| b.is_ascii_alphabetic()))
                .unwrap_or("en")
                .into()
        };
        self.refresh_geo();
    }
    pub fn frame_selection(&self) -> Option<(&str, u64)> {
        self.selection
            .as_ref()
            .map(|(kind, id)| (kind.as_str(), *id))
    }
    pub fn clear_home(&mut self) {
        self.home = None;
        self.home_country = None;
        for f in self.flows.values_mut() {
            f.check_rtt(None);
        }
    }
    pub fn set_home(&mut self, lat: f64, lon: f64, radius_km: f64, country: Option<&str>) {
        if (-90.0..=90.0).contains(&lat)
            && (-180.0..=180.0).contains(&lon)
            && (0.0..=20_100.).contains(&radius_km)
        {
            self.home = Some((lat, lon, radius_km));
        }
        self.home_country = country
            .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic()))
            .map(str::to_ascii_uppercase);
    }
    pub fn set_interfaces(&mut self, interfaces: &[ng_proto::InterfaceInfo]) {
        self.interfaces = interfaces.iter().map(|i| (i.idx, i.kind)).collect();
        self.iface_names = interfaces.iter().map(|i| (i.idx, i.name.clone())).collect();
        self.set_local_addresses(
            interfaces
                .iter()
                .flat_map(|i| i.addrs.iter().map(|a| a.addr())),
        );
    }
    pub fn set_local_addresses(&mut self, addrs: impl IntoIterator<Item = IpAddr>) {
        self.locals = addrs.into_iter().map(ng_geo::normalized).collect();
    }
    pub fn load_geo(&mut self, dir: &Path, fallback: Option<&Path>) -> Result<(), String> {
        self.geo = GeoDb::open(dir, fallback)?;
        self.geo_paths = Some((dir.to_path_buf(), fallback.map(Path::to_path_buf)));
        self.refresh_geo();
        Ok(())
    }
    fn refresh_geo(&mut self) {
        if self.source == "synthetic" && self.demo_seq > 0 {
            return;
        }
        for f in self.flows.values_mut() {
            let g = self.geo.lookup(f.row.remote_ip, &self.locale);
            f.row.dbip = g.dbip;
            f.row.country_level = g.country_level;
            f.row.country = g.country;
            f.row.city = g.city;
            f.row.lat = g.lat;
            f.row.lon = g.lon;
            f.row.asn = g.asn;
            f.anycast = g.is_anycast;
            f.row.anycast = g.is_anycast;
            f.row.location_uncertain = g.is_anycast;
            f.row.organization = g.organization;
            f.row.location_accuracy_km = g.accuracy_km;
            f.check_rtt(self.home);
        }
    }
    pub fn open_store(&mut self, dir: &Path) -> Result<(), String> {
        let store = store::Store::open(dir)?;
        if store.read_only {
            // A newer version may have moved or renamed tables and preference keys.
            self.store = Some(store);
            return Ok(());
        }
        let (id, apps) = store.identities()?;
        self.next_id = self.next_id.max(id);
        self.apps.extend(apps);
        if let Some(value) = store.read_pref("settings")?
            && let (Some(defaults), Some(saved)) =
                (self.settings.as_object_mut(), value.as_object())
        {
            defaults.extend(saved.clone());
        }
        self.watch = query::watch_countries(&self.settings);
        if let Some(baseline) = store.read_pref("learning")? {
            self.baseline = serde_json::from_value(baseline).map_err(|e| e.to_string())?;
        }
        if let Some(alerts) = store.read_pref("recent_alerts")? {
            self.alerts = serde_json::from_value(alerts).map_err(|e| e.to_string())?;
            self.next_alert = self
                .alerts
                .values()
                .filter_map(|a| a["alertId"].as_u64())
                .max()
                .unwrap_or(0)
                .saturating_add(1);
        }
        if let Some(value) = store.read_pref("trust")? {
            self.trust = serde_json::from_value(value).map_err(|e| e.to_string())?;
        }
        self.next_rule = self.trust.iter().map(|t| t.rule_id).max().unwrap_or(0) + 1;
        if let Some(value) = store.read_pref("trackers")? {
            self.lists = serde_json::from_value(value).map_err(|e| e.to_string())?;
            self.lists.refresh_builtin();
        }
        if let Some(value) = store.read_pref("app_appearance")? {
            self.appearance = serde_json::from_value(value).map_err(|e| e.to_string())?;
        }
        for (group, id) in &self.apps {
            if let Some(pref) = self.appearance.get(group) {
                if pref.hidden {
                    self.hidden.insert(*id);
                }
                if let Some(rgb) = pref.color {
                    self.colors.insert(*id, rgb);
                }
            }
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
    pub fn new_alert_count(&self) -> u32 {
        self.alerts
            .values()
            .filter(|a| a["status"] == "new")
            .count()
            .min(u32::MAX as usize) as u32
    }
    pub fn enable_alert_events(&mut self) {
        self.alert_changes.get_or_insert_with(BTreeMap::new);
    }
    pub fn take_alert_events(&mut self) -> Vec<(&'static str, Value)> {
        let Some(changes) = self.alert_changes.as_mut() else {
            return Vec::new();
        };
        std::mem::take(changes)
            .into_iter()
            .filter_map(|(key, created)| {
                let mut alert = self.alerts.get(&key)?.clone();
                alert["appName"] = alert["app"].clone();
                Some((
                    if created {
                        "alert.new"
                    } else {
                        "alert.updated"
                    },
                    alert,
                ))
            })
            .collect()
    }
    pub fn store_state(&self) -> (bool, bool) {
        (
            self.store.as_ref().is_some_and(|s| s.read_only),
            self.history_error,
        )
    }
    pub fn is_learning(&self) -> bool {
        self.now < self.baseline.until
    }
    pub fn has_location_database(&self) -> bool {
        let [city, _, fallback] = self.geo.status();
        city || fallback
    }
    pub fn merge_proxy_traffic(&self) -> bool {
        self.settings["mergeProxyTraffic"].as_bool().unwrap_or(true)
    }
    pub fn frame_filter(&self) -> (&HashSet<u32>, Option<u32>, &str, bool, u8) {
        (
            &self.hidden,
            self.focus,
            &self.search,
            self.settings["showLan"].as_bool().unwrap_or(false),
            self.window,
        )
    }
    pub fn frame_rows(&self) -> impl Iterator<Item = &FlowRow> {
        self.by_id
            .values()
            .filter_map(|k| self.flows.get(k))
            .map(|f| &*f.row)
    }
    pub fn render_rows(&self) -> impl Iterator<Item = &FlowRow> {
        self.frame_rows().filter(|r| {
            !r.ended
                && !r.nat_copy
                && !self.hidden.contains(&r.app_id)
                && self.focus.is_none_or(|id| id == r.app_id)
                && (self.search.is_empty()
                    || r.app.to_lowercase().contains(&self.search)
                    || r.host.as_deref().unwrap_or("").contains(&self.search)
                    || r.remote_ip.to_string().contains(&self.search))
        })
    }
    fn retire(&mut self, key: &Key) {
        self.resolve_pending(*key, false);
        if let Some((index, _, mut f)) = self.flows.swap_remove_full(key) {
            if let Some(wake) = self.block_wake_us.get_mut(index / TICK_BLOCK) {
                *wake = 0;
            }
            if self.flows.len() <= 1 {
                self.rows_in_id_order = true;
            } else if index < self.flows.len().saturating_sub(1) {
                self.rows_in_id_order = false;
            }
            self.save_tombstone(&f.row);
            if !f.row.nat_copy {
                self.baseline.observe(&mut f, self.now);
            }
            self.by_id.remove(&f.row.flow_id);
            self.windows -= usize::from(f.handshake.is_some());
            self.windows -= usize::from(f.quic.is_some());
            if !f.row.nat_copy && self.store.as_ref().is_some_and(|s| !s.read_only) {
                if self.retired_rows.len() >= 4096 {
                    self.flush_state();
                }
                if self.retired_rows.len() < 4096 {
                    self.retired_rows.push(f.row.into_inner());
                }
            }
        }
    }
    pub fn app_color(&self, app_id: u32) -> Option<u32> {
        self.colors.get(&app_id).copied()
    }
    /// Whether storage-order iteration also yields increasing flow IDs.
    pub fn frame_rows_in_id_order(&self) -> bool {
        self.rows_in_id_order
    }
    /// Routing metadata revisions are unique to a flow's lifetime. Counter
    /// updates can still produce different frames with the same revision.
    pub fn frame_rows_with_revision(&self) -> impl Iterator<Item = (&FlowRow, (u64, u64))> {
        self.flows.values().map(|f| (&*f.row, f.row.stamp()))
    }
    pub fn unordered_frame_rows(&self) -> impl Iterator<Item = &FlowRow> {
        let settled = self.pending_nat.is_empty();
        self.flows
            .iter()
            .filter(move |(key, _)| settled || !self.pending_nat.contains_key(*key))
            .map(|(_, f)| &*f.row)
    }

    /// Account for contributing capture batches once, when publishing their first frame.
    pub fn record_frame_publication(&mut self, tick_unix_us: u64) {
        if matches!(self.source.as_str(), "helper" | "devHelper" | "terminal") {
            self.latency.publish(tick_unix_us);
        }
    }
    pub fn frame_id_range(&self) -> Option<(u64, u64, usize)> {
        Some((
            *self.by_id.first_key_value()?.0,
            *self.by_id.last_key_value()?.0,
            self.by_id.len(),
        ))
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
        if let Some(pref) = self.appearance.get(key) {
            if pref.hidden {
                self.hidden.insert(id);
            }
            if let Some(rgb) = pref.color {
                self.colors.insert(id, rgb);
            }
        }
        id
    }
    fn assign(&mut self, key: Key, pid: i32, comm: &str, confidence: u8) {
        if self
            .flows
            .get(&key)
            .is_some_and(|f| f.row.linked_flow_id.is_some() && !f.row.proxy_leg)
        {
            return;
        }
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
        f.monitor_process = identity.monitor_process;
        f.signing = identity.signing;
        f.row.signing = identity.signing;
        f.row.team_id = identity.team_id;
        f.row.category = if f.row.group_key.starts_with("bundle:") {
            "app"
        } else if f.background && f.row.launched_by.is_none() {
            "background"
        } else {
            "commandLine"
        }
        .into();
        f.exec_path = identity.exec_path;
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
        let src = SocketAddr::new(p.src, p.sport);
        let dst = SocketAddr::new(p.dst, p.dport);
        if let Some(tcp) = p.tcp {
            if self.dns_streams.len() >= 1024 && !self.dns_streams.contains_key(&(src, dst)) {
                return;
            }
            let state = self.dns_streams.entry((src, dst)).or_default();
            let mut messages = Vec::new();
            state.2 = packet.ts_us;
            let Some(prefix) = state.0.push(tcp.seq, payload) else {
                self.dns_streams.remove(&(src, dst));
                return;
            };
            while let Some(header) = prefix.get(state.1..state.1 + 2) {
                let n = u16::from_be_bytes([header[0], header[1]]) as usize;
                if n < 12 {
                    self.dns_streams.remove(&(src, dst));
                    return;
                }
                let next = state.1 + 2 + n;
                let Some(bytes) = prefix.get(state.1 + 2..next) else {
                    break;
                };
                if let Some(msg) = ng_parse::dns_message(bytes) {
                    messages.push(msg);
                }
                state.1 = next;
            }
            for msg in messages {
                self.cache_dns(packet, src, dst, msg);
            }
        } else if let Some(msg) = ng_parse::dns_message(payload) {
            self.cache_dns(packet, src, dst, msg);
        }
    }
    fn cache_dns(
        &mut self,
        packet: &Packet,
        src: SocketAddr,
        dst: SocketAddr,
        msg: ng_parse::DnsMessage,
    ) {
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
                self.dns_answers_changed = true;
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
        self.ingest_named(&packet, &packet.comm, |_| {});
    }
    fn ingest_named(&mut self, packet: &Packet, comm: &str, attributed: impl FnOnce(&FlowRow)) {
        let now = packet.ts_us;
        if self.packets == 0 {
            self.start = now;
            self.baseline.ensure_started(now);
            self.last_tick = now;
            self.last_second = now / 1_000_000;
        }
        self.now = self.now.max(now);
        self.packets += 1;
        let p = &packet.record;
        if let Some((kind, name)) = &packet.new_interface {
            self.interfaces.insert(p.iface, *kind);
            self.iface_names.insert(p.iface, name.clone());
        }
        if matches!(p.proto, 6 | 17) && (p.sport == 53 || p.dport == 53) {
            self.observe_dns(packet);
        }
        let (key, out) = key_for(p, &self.locals);
        if p.tcp.is_some_and(|tcp| tcp.flags & 0x12 == 2)
            && self.flows.get(&key).is_some_and(|f| f.closed_at.is_some())
        {
            self.retire(&key);
        }
        let kind = self.interfaces.get(&p.iface).copied();
        let forwarded = kind == Some(ng_proto::IfaceKind::Bridge)
            && !self.locals.is_empty()
            && !self.locals.contains(&p.src)
            && !self.locals.contains(&p.dst)
            && !p.src.is_loopback()
            && !p.dst.is_loopback();
        if forwarded {
            self.note_forwarded(key, now);
        }
        let new_flow = !self.flows.contains_key(&key);
        if new_flow {
            if self.flows.len() >= MAX_FLOWS
                && let Some(oldest) = self.by_id.first_key_value().map(|(_, key)| *key)
            {
                self.retire(&oldest);
                self.evicted += 1;
            }
            let id = self.next_id;
            self.next_id += 1;
            let mut f = Flow::new(id, key, now, self.geo.lookup(key.remote.ip(), &self.locale));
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
        if forwarded {
            let iface = self
                .iface_names
                .get(&p.iface)
                .cloned()
                .unwrap_or_else(|| format!("bridge{}", p.iface));
            let group = format!("synthetic:forwarded:{iface}");
            let id = self.app_id(&group);
            let f = self.flows.get_mut(&key).unwrap();
            f.row.app_id = id;
            f.row.group_key = group;
            f.row.app = format!("Shared network ({iface})");
            f.row.confidence = 95;
            f.row.path = "forwarded".into();
        } else if pid > 0 && (f.row.confidence < 95 || (out && f.row.pid != pid)) {
            self.assign(key, pid, comm, 95);
        } else if f.row.confidence < 90
            && let Some((pid, conf)) = self.socket_for(key)
            && conf >= f.row.confidence
        {
            self.assign(key, pid, "", conf);
        } else if f.row.app_id == 0 {
            self.assign(key, 0, "", 0);
        }
        let (index, _, f) = self.flows.get_full_mut(&key).expect("inserted flow");
        if let Some(wake) = self.block_wake_us.get_mut(index / TICK_BLOCK) {
            *wake = 0;
        }
        if f.row.iface.is_none() {
            f.row.iface = self.iface_names.get(&p.iface).cloned();
        }
        if !matches!(
            f.row.path.as_str(),
            "proxy" | "privateRelay" | "tunFakeIp" | "forwarded"
        ) && let Some(kind) = self.interfaces.get(&p.iface)
        {
            let path = match kind {
                ng_proto::IfaceKind::Tunnel if classify(f.row.remote_ip) == AddrClass::FakeIp => {
                    "tunFakeIp"
                }
                ng_proto::IfaceKind::Tunnel => "vpn",
                ng_proto::IfaceKind::Loopback => "loopback",
                ng_proto::IfaceKind::Wifi
                | ng_proto::IfaceKind::Ethernet
                | ng_proto::IfaceKind::Cellular
                | ng_proto::IfaceKind::Bridge => "direct",
                ng_proto::IfaceKind::Other => "unknown",
            };
            if f.row.path != path {
                f.row.path.clear();
                f.row.path.push_str(path);
            }
        }
        f.account(p, now, out);
        attributed(&f.row);
        if p.proto == 17
            && out
            && !f.parse_done
            && let Some(bytes) = p.payload.as_deref()
            && bytes.first().is_some_and(|b| b & 0xc0 == 0xc0)
            && (f.quic.is_some() || self.windows < MAX_WINDOWS)
        {
            if f.quic.is_none() {
                f.quic = Some(Box::default());
                self.windows += 1;
            }
            match f.quic.as_mut().unwrap().push(bytes) {
                Parsed::Done(info) => {
                    f.tls_seen = true;
                    f.ech = info.ech;
                    f.row.ech = info.ech;
                    f.row.pq_kex = info.pq_kex;
                    if info.ech {
                        f.row.outer_sni = info.sni.clone();
                    }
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

        if !f.parse_done
            && out
            && let (Some(tcp), Some(bytes)) = (p.tcp, p.payload.as_deref())
            && !bytes.is_empty()
        {
            if f.handshake.is_none() && self.windows < MAX_WINDOWS {
                f.handshake = Some(Box::new(
                    f.base_seq.map(Reassembly::starting_at).unwrap_or_default(),
                ));
                self.windows += 1;
            }
            let window = f
                .handshake
                .as_mut()
                .and_then(|w| w.push(tcp.seq.wrapping_add(u32::from(tcp.flags & 2 != 0)), bytes));
            let mut name = None;
            let mut target_port = None;
            match window {
                Some([]) => {}
                Some(prefix)
                    if matches!(prefix[0], 4 | 5)
                        && (f.row.remote_ip.is_loopback() || f.row.remote_port == 1080) =>
                {
                    match ng_parse::proxy_target(prefix) {
                        Parsed::Done((host, port)) => {
                            target_port = Some(port);
                            name = Some((host, "proxyRequest"));
                            f.parse_done = true;
                        }
                        Parsed::Invalid => f.parse_done = true,
                        Parsed::NeedMore => {}
                    }
                }
                Some(prefix) if prefix[0] == 22 => match ng_parse::client_hello(prefix) {
                    Parsed::Done(tls) => {
                        f.tls_seen = true;
                        f.ech = tls.ech;
                        f.row.ech = tls.ech;
                        f.row.pq_kex = tls.pq_kex;
                        if tls.ech {
                            f.row.outer_sni = tls.sni.clone();
                        }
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
                        if h.proxy {
                            target_port = h.port;
                        }
                        name = Some((h.host, if h.proxy { "proxyRequest" } else { "httpHost" }));
                        f.parse_done = true;
                    }
                    Parsed::Invalid => f.parse_done = true,
                    Parsed::NeedMore => {}
                },
                _ => f.parse_done = true,
            }
            if let Some((host, source)) = name {
                if key.remote.ip().is_loopback()
                    && source == "proxyRequest"
                    && let Some(port) = target_port
                    && self.proxy_pending.len() < 4096
                {
                    self.proxy_pending.insert(
                        f.row.flow_id,
                        (key, host.clone(), port, f.row.first_seen_us),
                    );
                }
                f.name(host, source);
            }
            f.parse_done |= p.flags & (PKT_PAYLOAD_TRUNCATED | PKT_PAYLOAD_SHED) != 0;
            if f.parse_done && f.handshake.take().is_some() {
                self.windows -= 1;
            }
        }
        self.account_packet(key, now, p.ip_len, out, new_flow, kind);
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
        let previous = self.last_tick;
        let rate_step = model::rate_step(now - previous);
        self.last_tick = now;
        self.settle_pending_nat(now, false);
        if !self.proxy_pending.is_empty() {
            self.correlate_proxies(now);
        }
        let mut retired = vec![];
        // After a swap removal, scatter dense IDs or sort sparse ones so the
        // activity sample still adds floating-point rates in ascending ID order.
        let ordered = self.rows_in_id_order;
        let mut dense = (sample && !ordered)
            .then(|| self.frame_id_range())
            .flatten()
            .and_then(|(first, last, count)| {
                let span = last.saturating_sub(first).saturating_add(1);
                (span <= 2 * count as u64).then(|| (first, vec![[0.0; 2]; span as usize]))
            });
        let mut sparse = Vec::new();
        let mut ordered_total = [0.0; 2];
        if self.rare_day != Some(now / DAY) {
            self.rare_day = Some(now / DAY);
            self.rare = self.baseline.rare_countries(now);
        }
        let uploads = self
            .upload
            .iter()
            .map(|(id, v)| {
                (
                    *id,
                    v.iter()
                        .filter(|(s, _)| s.saturating_add(60) > second)
                        .fold(0_u64, |a, (_, b)| a.saturating_add(*b)),
                )
            })
            .collect();
        // Evaluate at most 2,000 flows each tick. Keep alert ordering stable when
        // the round-robin cursor wraps to the first flow.
        let limit = self.flows.len().min(2_000);
        let mut evaluation = Vec::with_capacity(limit);
        if ordered && limit != 0 {
            let start = self
                .flows
                .partition_point(|_, f| f.row.flow_id <= self.eval_cursor);
            let tail = (self.flows.len() - start).min(limit);
            let wrapped = limit - tail;
            let last = if wrapped == 0 {
                start + tail - 1
            } else {
                wrapped - 1
            };
            self.eval_cursor = self.flows.get_index(last).unwrap().1.row.flow_id;
            evaluation.extend(0..wrapped);
            evaluation.extend(start..start + tail);
        } else {
            let tail = self.by_id.range(self.eval_cursor.saturating_add(1)..);
            let head = self.by_id.range(..=self.eval_cursor);
            for (&id, key) in tail.chain(head).take(limit) {
                self.eval_cursor = id;
                evaluation.push(self.flows.get_index_of(key).expect("indexed flow"));
            }
            evaluation.sort_unstable_by_key(|&i| self.flows.get_index(i).unwrap().1.row.flow_id);
        }
        let policy = rules::Policy {
            lists: &self.lists,
            trust: &self.trust,
            sensitivity: self.settings["sensitivity"].as_str().unwrap_or("standard"),
            watch: &self.watch,
            baseline: &self.baseline,
            rare: &self.rare,
            browsers: self.settings["extraBrowsers"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[]),
            home: self
                .home_country
                .as_deref()
                .or_else(|| self.settings["homeCountry"].as_str()),
            now,
            idle_secs: self.idle_secs,
            uploads: &uploads,
        };
        // Maintain all flows in storage order to avoid a second socket hash
        // and a random write per entry in a 100,000-flow table.
        let refresh_names = std::mem::take(&mut self.dns_answers_changed);
        let flow_count = self.flows.len();
        self.block_wake_us
            .resize(flow_count.div_ceil(TICK_BLOCK), 0);
        for (block, wake) in self.block_wake_us.iter_mut().enumerate() {
            if !refresh_names && now < *wake {
                continue;
            }
            *wake = u64::MAX;
            let start = block * TICK_BLOCK;
            let end = (start + TICK_BLOCK).min(flow_count);
            for (key, f) in &mut self.flows[start..end] {
                f.rates(now, previous, rate_step);
                if sample && !f.row.nat_copy {
                    let rates = [f.row.up_bps, f.row.down_bps];
                    if ordered {
                        ordered_total[0] += rates[0];
                        ordered_total[1] += rates[1];
                    } else if let Some((first, slots)) = &mut dense {
                        slots[(f.row.flow_id - *first) as usize] = rates;
                    } else {
                        sparse.push((f.row.flow_id, rates));
                    }
                }
                let idle = now.saturating_sub(f.row.last_seen_us);
                if self.windows != 0 && now.saturating_sub(f.row.first_seen_us) > 2_000_000 {
                    let released = usize::from(f.handshake.take().is_some())
                        + usize::from(f.quic.take().is_some());
                    self.windows -= released;
                    f.parse_done |= released != 0;
                }
                if refresh_names
                    && f.row.name_source == "none"
                    && let Some((name, expiry)) = self.names.get(&key.remote.ip())
                    && *expiry >= now
                {
                    f.name(name.clone(), "dns");
                }
                if idle >= f.idle_timeout_us
                    || f.closed_at
                        .is_some_and(|t| now.saturating_sub(t) >= 5_000_000)
                {
                    retired.push((f.row.flow_id, *key));
                }
                if *wake != 0 {
                    *wake = (*wake).min(f.next_maintenance_us());
                }
            }
        }
        for i in evaluation {
            let (key, f) = self.flows.get_index_mut(i).expect("indexed flow");
            if !f.row.nat_copy && !self.pending_nat.contains_key(key) {
                f.check_rtt(self.home);
                rules::evaluate(f, &policy);
                for (category, score) in
                    [("security", f.row.score), ("privacy", f.row.privacy_score)]
                {
                    let risk = rules::level(score, policy.sensitivity);
                    if risk == "none" {
                        continue;
                    }
                    let Some(signal) =
                        f.row.reasons.iter().find(|id| {
                            (id.as_str() == "TRACKER_DOMAIN") == (category == "privacy")
                        })
                    else {
                        continue;
                    };
                    let dimension = match signal.as_str() {
                        "UNUSUAL_COUNTRY" => f.row.country.clone().unwrap_or_default(),
                        "NO_SNI" | "SNI_IP_LITERAL" | "DIRECT_IP" | "NONSTANDARD_PORT"
                        | "HIGH_UPLOAD_RATIO" | "TRACKER_DOMAIN" => f
                            .row
                            .registrable
                            .clone()
                            .unwrap_or_else(|| match f.row.remote_ip {
                                IpAddr::V4(ip) => format!(
                                    "{}/24",
                                    std::net::Ipv4Addr::from(u32::from(ip) & 0xffff_ff00)
                                ),
                                IpAddr::V6(ip) => format!(
                                    "{}/48",
                                    std::net::Ipv6Addr::from(u128::from(ip) & (u128::MAX << 80))
                                ),
                            }),
                        _ => f
                            .exec_path
                            .clone()
                            .unwrap_or_else(|| f.row.group_key.clone()),
                    };
                    let base = format!("{category}|{}|{signal}|{dimension}", f.row.group_key);
                    let k = base.clone();
                    if let Some(a) = self.alerts.get_mut(&k) {
                        let last = a["lastSeenUs"].as_u64().unwrap_or(0);
                        let muted = a["status"] == "muted"
                            && a["muteUntilUs"].as_u64().is_none_or(|t| t > now);
                        if a["status"] == "trusted"
                            || muted
                            || f.row.last_seen_us.saturating_sub(last) <= DAY
                        {
                            let changed = a["status"] == "muted" && !muted
                                || f.row.flow_id > a["lastFlowId"].as_u64().unwrap_or(0)
                                || f.row.last_seen_us > last
                                || score as u64 > a["score"].as_u64().unwrap_or(0);
                            self.alerts_dirty |= changed;
                            if changed && let Some(changes) = &mut self.alert_changes {
                                changes.entry(k.clone()).or_insert(false);
                            }
                            if a["status"] == "muted" && !muted {
                                a["status"] = json!("new");
                            }
                            if f.row.flow_id > a["lastFlowId"].as_u64().unwrap_or(0) {
                                a["hitCount"] = json!(a["hitCount"].as_u64().unwrap_or(1) + 1);
                                a["lastFlowId"] = json!(f.row.flow_id);
                            }
                            if f.row.last_seen_us > last {
                                a["lastSeenUs"] = json!(f.row.last_seen_us);
                            }
                            if score as u64 > a["score"].as_u64().unwrap_or(0) {
                                a["score"] = json!(score);
                                a["risk"] = json!(risk);
                            }
                            continue;
                        }
                        let old_id = a["alertId"].as_u64().unwrap_or(0);
                        if let Some(old) = self.alerts.remove(&k) {
                            self.alerts.insert(format!("{base}#{old_id}"), old);
                        }
                    }
                    if self.alerts.len() < 10_000 {
                        self.alerts_dirty = true;
                        if let Some(changes) = &mut self.alert_changes {
                            changes.insert(k.clone(), true);
                        }
                        self.alerts.insert(k,json!({"alertId":self.next_alert,"hitCount":1,"lastFlowId":f.row.flow_id,"primarySignal":signal,"appId":f.row.app_id,"app":f.row.app,"host":f.row.host,"registrable":f.row.registrable,"asn":f.row.asn,"teamId":f.row.team_id,"remoteIp":f.row.remote_ip,"country":f.row.country,"category":category,"risk":risk,"score":score,"reasons":f.row.reasons,"status":"new","firstSeenUs":f.row.first_seen_us,"lastSeenUs":f.row.last_seen_us,"flowId":f.row.flow_id}));
                        self.next_alert += 1;
                    }
                }
            }
        }
        retired.sort_unstable_by_key(|&(id, _)| id);
        for (_, key) in retired {
            self.retire(&key);
        }
        if sample {
            // Floating-point sums keep the same order on all runs and CPUs.
            let add = |[up, down]: [f64; 2], [a, b]: [f64; 2]| [up + a, down + b];
            let total = if ordered {
                ordered_total
            } else if let Some((_, slots)) = dense {
                slots.into_iter().fold([0.0; 2], add)
            } else {
                sparse.sort_unstable_by_key(|&(id, _)| id);
                sparse
                    .into_iter()
                    .map(|(_, rates)| rates)
                    .fold([0.0; 2], add)
            };
            self.expire_snapshots();
            self.maintain_history(now);
            if self.last_flush == 0 || now.saturating_sub(self.last_flush) >= 60_000_000 {
                self.last_flush = now;
                for f in self.flows.values_mut() {
                    if f.baseline_at.is_none()
                        && now.saturating_sub(f.row.first_seen_us) < 3_000_000
                    {
                        continue;
                    }
                    if !f.row.nat_copy {
                        self.baseline.observe(f, now);
                    }
                }
            }
            if self
                .last_write
                .is_none_or(|t| now.saturating_sub(t) >= 2_000_000)
            {
                self.last_write = Some(now);
                self.flush_state();
            }
            self.last_second = second;
            self.activity
                .push_back(json!({"tsUs":now,"up":total[0],"down":total[1]}));
            if self.activity.len() > 3600 {
                self.activity.pop_front();
            }
            self.pending_dns
                .retain(|_, (_, t)| now.saturating_sub(*t) <= 10_000_000);
            self.names.retain(|_, (_, t)| *t >= now);
            self.dns_streams
                .retain(|_, (_, _, t)| now.saturating_sub(*t) <= 2_000_000);
        }
    }

    fn maintain_history(&mut self, now: u64) {
        let Some(store) = self.store.as_ref().filter(|s| !s.read_only) else {
            return;
        };
        if self
            .last_prune
            .is_some_and(|ts| now.saturating_sub(ts) < 3_600_000_000)
        {
            return;
        }
        let vacuum = self
            .last_vacuum
            .is_none_or(|ts| now.saturating_sub(ts) >= DAY);
        let days = self.settings["retentionDays"].as_u64().unwrap_or(7);
        if store.maintenance(now, days, vacuum).is_err() {
            self.history_error = true;
            return;
        }
        if vacuum {
            self.last_vacuum = Some(now);
        }
        self.last_prune = Some(now);
        if days > 0 {
            let cutoff = now.saturating_sub(days.saturating_mul(DAY));
            let old_len = self.alerts.len();
            self.alerts.retain(|_, a| {
                a["status"] == "trusted" || a["lastSeenUs"].as_u64().unwrap_or(0) >= cutoff
            });
            self.alerts_dirty |= old_len != self.alerts.len();
        }
    }
    fn flush_state(&mut self) {
        let Some(store) = self.store.as_mut().filter(|s| !s.read_only) else {
            return;
        };
        let mut state = Vec::new();
        if self.baseline.dirty {
            state.push(("learning", json!(self.baseline)));
        }
        if self.alerts_dirty {
            let mut saved = json!(self.alerts);
            if self.settings["recordHostnames"] == false
                && let Some(rows) = saved.as_object_mut()
            {
                for row in rows.values_mut() {
                    row["host"] = row["registrable"].clone();
                }
            }
            state.push(("recent_alerts", saved));
        }
        match store.write_batch(
            &self.retired_rows,
            &self.minutes,
            &self.settings,
            self.now,
            &state,
        ) {
            Ok(()) => {
                self.retired_rows.clear();
                self.minutes.clear();
                self.baseline.dirty = false;
                self.alerts_dirty = false;
            }
            Err(_) => {
                self.history_error = true;
            }
        }
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        if self.store.as_ref().is_some_and(|s| !s.read_only) {
            self.settle_pending_nat(self.now, true);
            let keys: Vec<_> = self.by_id.values().copied().collect();
            for key in keys {
                self.retire(&key);
            }
            self.flush_state();
        }
    }
}
