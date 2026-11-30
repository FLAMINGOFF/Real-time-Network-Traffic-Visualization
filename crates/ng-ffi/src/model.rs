use crate::layout::*;
use foldhash::{HashMap, HashMapExt};
use ng_engine::FlowRow;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::net::IpAddr;
use xxhash_rust::xxh64::xxh64;
#[path = "aggregate.rs"]
mod aggregate;
#[path = "inspect.rs"]
mod inspect;
#[path = "starmap.rs"]
pub(crate) mod starmap;
#[path = "windows.rs"]
mod windows;
use aggregate::{PlaceKey, ServiceKey};
use starmap::StarLayout;

#[cfg(test)]
#[path = "replay_golden.rs"]
mod replay_golden;
#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;

const ARCS: usize = 5_000;
const NODES: usize = 2_000;
const APPS: usize = 1_000;
const ENTITIES: usize = 600;
const EDGES: usize = 3_000;
const STRINGS: usize = 1 << 20;

pub struct NgFrame {
    pub header: NgFrameHeader,
    arcs: Vec<NgArc>,
    nodes: Vec<NgNode>,
    pub(crate) apps: Vec<NgAppSlot>,
    entities: Vec<NgStarEntity>,
    edges: Vec<NgStarEdge>,
    strings: Vec<u8>,
}

#[derive(Default, Clone, Copy)]
struct Traffic {
    up: f32,
    down: f32,
    count: u32,
    risk: u8,
    privacy: u8,
    first: Option<u64>,
    last: u64,
    flags: u8,
    dbip: bool,
}
impl Traffic {
    fn add(&mut self, other: Self) {
        self.up += other.up;
        self.down += other.down;
        self.count = self.count.saturating_add(other.count);
        self.risk = self.risk.max(other.risk);
        self.privacy = self.privacy.max(other.privacy);
        self.first = match (self.first, other.first) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.last = self.last.max(other.last);
        self.flags |= other.flags;
        self.dbip |= other.dbip;
    }
    fn rate(self) -> f32 {
        self.up + self.down
    }
    fn priority(self, other: Self) -> Ordering {
        (self.risk >= 2)
            .cmp(&(other.risk >= 2))
            .then_with(|| self.rate().total_cmp(&other.rate()))
    }
    fn draw(self, other: Self) -> Ordering {
        self.risk
            .cmp(&other.risk)
            .then_with(|| self.rate().total_cmp(&other.rate()))
    }
    fn age(self, now: u64) -> f32 {
        (now.saturating_sub(self.first.unwrap_or(now))
            .min(3_600_000_000) as f32)
            / 1_000_000.0
    }
}
fn rank(x: &str) -> u8 {
    match x {
        "low" => 1,
        "medium" => 2,
        "high" => 3,
        _ => 0,
    }
}
fn pair_id(app: u32, node: u64) -> u64 {
    let mut key = [0; 12];
    key[..4].copy_from_slice(&app.to_le_bytes());
    key[4..].copy_from_slice(&node.to_le_bytes());
    xxh64(&key, 0)
}
#[derive(Default)]
struct Strings {
    data: Vec<u8>,
    refs: HashMap<String, NgStrRef>,
}
impl Strings {
    fn label(&mut self, value: &str) -> NgStrRef {
        if value.len() > 120 {
            self.intern(&format!("{}…", &value[..value.floor_char_boundary(117)]))
        } else {
            self.intern(value)
        }
    }
    fn intern(&mut self, value: &str) -> NgStrRef {
        if let Some(&r) = self.refs.get(value) {
            return r;
        }
        if value.len() > STRINGS - self.data.len() {
            return NgStrRef::default();
        }
        let r = NgStrRef {
            off: self.data.len() as u32,
            len: value.len() as u32,
        };
        self.data.extend_from_slice(value.as_bytes());
        self.refs.insert(value.to_owned(), r);
        r
    }
}

struct Spark {
    second: u64,
    values: [f32; 60],
}
impl Spark {
    fn update(&mut self, second: u64, rate: f32) -> [f32; 60] {
        let n = second.saturating_sub(self.second).min(60) as usize;
        self.values.rotate_left(n);
        self.values[60 - n..].fill(0.0);
        self.values[59] = rate;
        self.second = second;
        self.values
    }
}

type FrameFilter<'a> = (&'a HashSet<u32>, Option<u32>, &'a str, bool, u8);
#[derive(Default, Copy, Clone, PartialEq, Eq)]
enum Selection {
    #[default]
    None,
    App(u32),
    Node(u64),
    Arc(u64),
    Flow(u64),
}
#[derive(Default)]
pub(crate) struct FrameBuilder {
    keep_proxy_legs: bool,
    selection: Selection,
    flow_arc: Option<u64>,
    windows: windows::Windows,
    layout: StarLayout,
    sparks: HashMap<u32, Spark>,
    last_time: u64,
}
struct App<'a> {
    row: &'a FlowRow,
    t: Traffic,
}
struct Node<'a> {
    key: PlaceKey<'a>,
    coords: [f32; 2],
    t: Traffic,
}
struct Service<'a> {
    key: ServiceKey<'a>,
    anchor: [f32; 2],
    anchor_rate: f32,
    t: Traffic,
}
#[derive(Default)]
struct Groups<'a> {
    apps: HashMap<u32, App<'a>>,
    nodes: HashMap<u64, Node<'a>>,
    arcs: HashMap<(u32, u64), Traffic>,
    services: HashMap<u64, Service<'a>>,
    edges: HashMap<(u32, u64), Traffic>,
    endpoints: HashMap<(u64, IpAddr), (f32, [f32; 2])>,
}
impl<'a> Groups<'a> {
    fn collect(
        rows: impl Iterator<Item = (&'a FlowRow, f32, f32, u32)>,
        header: &mut NgFrameHeader,
        filter: FrameFilter<'_>,
    ) -> Self {
        let mut g = Self::default();
        // A busy endpoint often has many simultaneous sockets. Sum once per
        // route before distributing its traffic to the render groups.
        let mut routes = HashMap::new();
        let (hide, focus, search, show_lan, window) = filter;
        let now = header.engine_time_us;
        let live_us = match window {
            1 => 300_000_000,
            2 => 3_600_000_000,
            _ => 30_000_000,
        };
        header.time_window = window;
        if focus.is_some() {
            header.flags |= 32;
        }
        if !search.is_empty() {
            header.flags |= 16;
        }
        for (row, up, down, count) in rows {
            let idle = now.saturating_sub(row.last_seen_us);
            if window == 0 && ((row.ended && idle >= 5_000_000) || idle >= live_us + 3_000_000) {
                continue;
            }
            let Some(place) = PlaceKey::from_row(row) else {
                continue;
            };
            if !show_lan && place == PlaceKey::Lan {
                continue;
            }
            let (app, node) = (row.app_id, place.id());
            let mut flags = if aggregate::matches(row, search) {
                64
            } else {
                0
            };
            if row.privacy_score > 0 && row.reasons.iter().any(|r| r == "TRACKER_DOMAIN") {
                flags |= 32;
            }
            flags |= match row.path.as_str() {
                "vpn" | "tunFakeIp" => 8,
                "proxy" | "privateRelay" => 16,
                _ => 0,
            };
            if matches!(place, PlaceKey::Unknown | PlaceKey::LocalProxy { .. })
                || row.location_uncertain
            {
                flags |= 4;
            }
            let t = Traffic {
                up,
                down,
                count,
                risk: rank(&row.risk),
                privacy: match row.privacy_score {
                    70.. => 3,
                    45.. => 2,
                    25.. => 1,
                    _ => 0,
                },
                first: Some(row.first_seen_us),
                last: row.last_seen_us,
                dbip: row.dbip,
                flags,
            };
            header.total_up_bps += t.up;
            header.total_down_bps += t.down;
            header.flows_active = header.flows_active.saturating_add(t.count);
            header.max_risk = header.max_risk.max(t.risk);
            let service = ServiceKey::from_row(row);
            routes
                .entry((app, node, service.id(), row.remote_ip))
                .or_insert_with(|| (row, place, service, Traffic::default()))
                .3
                .add(t);
        }
        let mut routes: Vec<_> = routes.into_iter().collect();
        routes.sort_unstable_by_key(|(key, _)| *key);
        for ((app, node, id, remote), (row, place, service, t)) in routes {
            g.apps
                .entry(app)
                .or_insert_with(|| App {
                    row,
                    t: Traffic::default(),
                })
                .t
                .add(t);
            if hide.contains(&app) || focus.is_some_and(|x| app != x) {
                continue;
            }
            let coords = place.coords(row, [header.home_lat, header.home_lon]);
            g.nodes
                .entry(node)
                .or_insert_with(|| Node {
                    key: place,
                    coords,
                    t: Traffic::default(),
                })
                .t
                .add(t);
            g.arcs.entry((app, node)).or_default().add(t);
            g.services
                .entry(id)
                .or_insert_with(|| Service {
                    key: service,
                    anchor: coords,
                    anchor_rate: -1.0,
                    t: Traffic::default(),
                })
                .t
                .add(t);
            g.edges.entry((app, id)).or_default().add(t);
            g.endpoints.entry((id, remote)).or_insert((0.0, coords)).0 += t.rate();
        }
        for ((id, _), (rate, coords)) in g.endpoints.drain() {
            let s = g.services.get_mut(&id).unwrap();
            if rate > s.anchor_rate || (rate == s.anchor_rate && coords < s.anchor) {
                s.anchor = coords;
                s.anchor_rate = rate;
            }
        }
        g
    }
}
impl FrameBuilder {
    pub(crate) fn build_for_engine(
        &mut self,
        engine: &ng_engine::Engine,
        header: NgFrameHeader,
    ) -> NgFrame {
        self.keep_proxy_legs = !engine.merge_proxy_traffic();
        let selection = match engine.frame_selection() {
            Some(("app", id)) => u32::try_from(id).map_or(Selection::None, Selection::App),
            Some(("node", id)) => Selection::Node(id),
            Some(("arc", id)) => Selection::Arc(id),
            Some(("flow", id)) => Selection::Flow(id),
            _ => Selection::None,
        };
        if self.selection != selection {
            self.flow_arc = None;
            self.selection = selection;
        }
        // Flow ids are usually dense. A sequential table scan followed by
        // placement at the id offset preserves replay order without hashing
        // each socket tuple a second time. Old long-lived flows can make the
        // id span sparse; sort cached numeric ids in that case.
        let frame_rows = engine
            .frame_id_range()
            .map(|(first, last, count)| {
                let span = last.saturating_sub(first).saturating_add(1);
                if span <= count.saturating_mul(2) as u64 {
                    let mut slots = vec![None; span as usize];
                    for row in engine.unordered_frame_rows() {
                        slots[(row.flow_id - first) as usize] = Some(row);
                    }
                    slots
                } else {
                    let mut rows: Vec<_> = engine
                        .unordered_frame_rows()
                        .map(|r| (r.flow_id, r))
                        .collect();
                    rows.sort_unstable_by_key(|(id, _)| *id);
                    rows.into_iter().map(|(_, r)| Some(r)).collect()
                }
            })
            .unwrap_or_default();
        let mut frame = self.build(
            frame_rows.into_iter().flatten(),
            header,
            engine.frame_filter(),
        );
        for app in &mut frame.apps {
            if let Some(rgb) = engine.app_color(app.app_id) {
                app.flags |= 16;
                app.color_override = rgb & 0x00ff_ffff;
            }
        }
        frame
    }
    pub(crate) fn build<'a>(
        &mut self,
        rows: impl Iterator<Item = &'a FlowRow>,
        mut header: NgFrameHeader,
        filter: FrameFilter<'_>,
    ) -> NgFrame {
        let now = header.engine_time_us;
        let keep_legs = self.keep_proxy_legs;
        let selection = self.selection;
        if now < self.last_time {
            *self = Self::default();
            self.keep_proxy_legs = keep_legs;
            self.selection = selection;
        }
        self.last_time = now;
        let second = now / 1_000_000;
        self.sparks
            .retain(|_, s| second.saturating_sub(s.second) < 60);
        self.windows.begin(now);
        let live_rows = rows.map(|r| {
            if selection == Selection::Flow(r.flow_id)
                && let Some(place) = PlaceKey::from_row(r)
            {
                self.flow_arc = Some(pair_id(r.app_id, place.id()));
            }
            self.windows.observe(r, filter.4 != 0);
            (r, r.up_bps as f32, r.down_bps as f32, u32::from(!r.ended))
        });
        let (mut live_header, mut live_filter) = (header, filter);
        live_filter.4 = 0;
        let live = Groups::collect(
            live_rows.filter(|(r, ..)| keep_legs || !r.proxy_leg),
            &mut live_header,
            live_filter,
        );
        self.windows.end();
        for (&id, a) in &live.apps {
            self.sparks
                .entry(id)
                .or_insert_with(|| Spark {
                    second,
                    values: [0.0; 60],
                })
                .update(second, a.t.rate());
        }
        let g = if filter.4 == 0 {
            header = live_header;
            live
        } else {
            Groups::collect(
                self.windows
                    .rows(filter.4)
                    .filter(|(r, ..)| keep_legs || !r.proxy_leg),
                &mut header,
                filter,
            )
        };
        let mut strings = Strings::default();
        let mut candidates: Vec<_> = g
            .arcs
            .into_iter()
            .map(|((app, node), t)| (app, node, pair_id(app, node), t))
            .collect();
        let selected = |(app, node, id, _): &(u32, u64, u64, Traffic)| match selection {
            Selection::App(a) => *app == a,
            Selection::Node(n) => *node == n,
            Selection::Arc(a) => *id == a,
            Selection::Flow(_) => self.flow_arc == Some(*id),
            Selection::None => false,
        };
        candidates.sort_unstable_by(|a, b| {
            selected(b)
                .cmp(&selected(a))
                .then_with(|| b.3.priority(a.3))
                .then(a.2.cmp(&b.2))
        });
        let mut needed_apps = HashSet::new();
        let mut needed_nodes = HashSet::new();
        let mut retained = Vec::new();
        for (app, node, id, t) in candidates {
            if retained.len() == ARCS
                || (needed_apps.len() == APPS && !needed_apps.contains(&app))
                || (needed_nodes.len() == NODES && !needed_nodes.contains(&node))
            {
                header.hidden_arc_count += 1;
                continue;
            }
            needed_apps.insert(app);
            needed_nodes.insert(node);
            retained.push((app, node, id, t));
        }
        header.hidden_node_count = (g.nodes.len() - needed_nodes.len()) as u32;
        let mut app_list: Vec<_> = g.apps.into_iter().collect();
        app_list.sort_unstable_by(|a, b| b.1.t.rate().total_cmp(&a.1.t.rate()).then(a.0.cmp(&b.0)));
        for (id, _) in &app_list {
            if needed_apps.len() == APPS {
                break;
            }
            needed_apps.insert(*id);
        }
        let mut app_indices = HashMap::new();
        let mut hashes = Vec::new();
        let mut apps: Vec<_> = app_list
            .into_iter()
            .filter(|(id, _)| needed_apps.contains(id))
            .enumerate()
            .map(|(slot, (id, a))| {
                app_indices.insert(id, slot as u16);
                let key = a.row.group_key.as_str();
                let hash = xxh64(key.as_bytes(), 0);
                hashes.push(hash);
                let spark = self.sparks.get_mut(&id).map_or([0.0; 60], |s| {
                    if s.second == second {
                        s.values
                    } else {
                        s.update(second, 0.0)
                    }
                });
                let (hide, focus, ..) = filter;
                use ng_engine::Signing;
                let category = match a.row.category.as_str() {
                    _ if header.source_kind == 2 => 5,
                    "system" => 0,
                    "app" if a.row.signing == Signing::Apple => 1,
                    "app" => 2,
                    "commandLine" => 3,
                    "background" => 4,
                    _ => 6,
                };
                let signing = match a.row.signing {
                    Signing::Apple if category == 0 => 0,
                    Signing::Apple => 1,
                    Signing::AppStore => 2,
                    Signing::DeveloperId => 3,
                    Signing::AdHoc => 4,
                    Signing::Unsigned => 5,
                    Signing::Invalid => 6,
                    Signing::Unknown => 7,
                };
                let flags = u8::from(hide.contains(&id))
                    | if header.source_kind == 2 { 8 } else { 0 }
                    | if focus == Some(id) { 64 } else { 0 }
                    | if key.starts_with("comm:") { 2 } else { 0 };
                NgAppSlot {
                    app_id: id,
                    color_index: (hash % 24) as u16,
                    risk: a.t.risk,
                    flags,
                    color_override: 0,
                    up_bps: a.t.up,
                    down_bps: a.t.down,
                    flows_active: a.t.count,
                    arc_count: 0,
                    category,
                    signing,
                    ui_presence: 3,
                    privacy: a.t.privacy,
                    star_pos: [0.0; 3],
                    display_name: strings.label(&a.row.app),
                    group_key: strings.intern(key),
                    icon_path: strings.intern(key.strip_prefix("path:").unwrap_or("")),
                    spark,
                }
            })
            .collect();
        let mut places: Vec<_> = g
            .nodes
            .into_iter()
            .filter(|(id, _)| needed_nodes.contains(id))
            .collect();
        places.sort_unstable_by(|a, b| a.1.t.draw(b.1.t).then(a.0.cmp(&b.0)));
        let mut node_indices = HashMap::new();
        let live_us = match header.time_window {
            1 => 300_000_000,
            2 => 3_600_000_000,
            _ => 30_000_000,
        };
        let nodes: Vec<_> = places
            .into_iter()
            .enumerate()
            .map(|(i, (id, n))| {
                node_indices.insert(id, i as u32);
                let t = n.t;
                let k = n.key.kind();
                let flags = if t.dbip { 64 } else { 0 }
                    | (t.flags & 4) >> 1
                    | (t.flags & 32) >> 3
                    | (t.flags & 64) >> 3
                    | if t.age(now) < 1.0 { 16 } else { 0 }
                    | if now.saturating_sub(t.last) >= live_us {
                        32
                    } else {
                        0
                    };
                NgNode {
                    id,
                    lat: n.coords[0],
                    lon: n.coords[1],
                    up_bps: t.up,
                    down_bps: t.down,
                    flows_active: t.count,
                    kind: k,
                    risk: t.risk,
                    flags,
                    precision: match k {
                        0 | 1 => k,
                        _ => 3,
                    },
                    label: strings.label(&n.key.label()),
                }
            })
            .collect();
        if nodes.iter().any(|n| n.flags & 64 != 0) {
            header.flags |= 4;
        }
        retained.sort_unstable_by(|a, b| a.3.draw(b.3).then(a.2.cmp(&b.2)));
        let arcs = retained
            .into_iter()
            .map(|(app, node, id, t)| {
                let slot = app_indices[&app];
                apps[slot as usize].arc_count += 1;
                let age_s = t.age(now);
                let flags = t.flags
                    | u8::from(age_s < 1.0)
                    | if now.saturating_sub(t.last) >= live_us {
                        2
                    } else {
                        0
                    };
                NgArc {
                    id,
                    app_id: app,
                    app_slot: slot,
                    node_index: node_indices[&node],
                    risk: t.risk,
                    flags,
                    flows_active: t.count,
                    up_bps: t.up,
                    down_bps: t.down,
                    age_s,
                    _reserved: 0,
                }
            })
            .collect();
        let mut edge_list: Vec<_> = g
            .edges
            .into_iter()
            .filter(|((app, _), _)| app_indices.contains_key(app))
            .collect();
        edge_list.sort_unstable_by(|a, b| b.1.priority(a.1).then(a.0.cmp(&b.0)));
        let mut included = HashSet::new();
        let mut selected = Vec::new();
        for ((app, service), t) in edge_list {
            if selected.len() == EDGES {
                break;
            }
            if included.len() == ENTITIES && !included.contains(&service) {
                continue;
            }
            included.insert(service);
            selected.push((app, service, t));
        }
        let mut service_list: Vec<_> = g
            .services
            .into_iter()
            .filter(|(id, _)| included.contains(id))
            .collect();
        service_list.sort_unstable_by_key(|(id, _)| *id);
        let mut service_indices = HashMap::new();
        let mut entities: Vec<_> = service_list
            .into_iter()
            .enumerate()
            .map(|(i, (id, s))| {
                service_indices.insert(id, i as u32);
                let t = s.t;
                NgStarEntity {
                    id,
                    pos: [0.0; 3],
                    anchor_lat: s.anchor[0],
                    anchor_lon: s.anchor[1],
                    up_bps: t.up,
                    down_bps: t.down,
                    kind: s.key.kind(),
                    risk: t.risk,
                    flags: (t.flags & 32) >> 5 | (t.flags & 64) >> 4,
                    _reserved: 0,
                    label: strings.label(&s.key.label()),
                }
            })
            .collect();
        selected.sort_unstable_by_key(|(app, service, _)| (*app, *service));
        let edges: Vec<_> = selected
            .into_iter()
            .map(|(app, id, t)| NgStarEdge {
                app_slot: u32::from(app_indices[&app]),
                entity_index: service_indices[&id],
                up_bps: t.up,
                down_bps: t.down,
                risk: t.risk,
                flags: t.flags & (16 | 32 | 64),
                _reserved: 0,
            })
            .collect();
        self.layout
            .update(now, &mut apps, &hashes, &mut entities, &edges);
        let frame = NgFrame {
            header,
            arcs,
            nodes,
            apps,
            entities,
            edges,
            strings: strings.data,
        };
        debug_assert!(frame.validate());
        frame
    }
}
impl NgFrame {
    fn validate(&self) -> bool {
        fn unique<T: Eq + std::hash::Hash>(vals: impl Iterator<Item = T>) -> bool {
            let mut seen = HashSet::new();
            vals.into_iter().all(|v| seen.insert(v))
        }
        let string = |r: NgStrRef| {
            self.strings
                .get(r.off as usize..r.off as usize + r.len as usize)
                .is_some_and(|bytes| std::str::from_utf8(bytes).is_ok())
        };
        self.header.magic == 0x3146474e
            && self.header.abi_version != 0
            && self.arcs.len() <= ARCS
            && self.nodes.len() <= NODES
            && self.apps.len() <= APPS
            && self.entities.len() <= ENTITIES
            && self.edges.len() <= EDGES
            && self.strings.len() <= STRINGS
            && unique(self.apps.iter().map(|a| a.app_id))
            && unique(self.nodes.iter().map(|n| n.id))
            && unique(self.arcs.iter().map(|a| a.id))
            && unique(self.entities.iter().map(|e| e.id))
            && self.arcs.iter().all(|a| {
                self.apps
                    .get(a.app_slot as usize)
                    .is_some_and(|s| s.app_id == a.app_id)
                    && (a.node_index as usize) < self.nodes.len()
            })
            && self.edges.iter().all(|e| {
                (e.app_slot as usize) < self.apps.len()
                    && (e.entity_index as usize) < self.entities.len()
            })
            && self.apps.iter().all(|a| {
                string(a.display_name)
                    && string(a.icon_path)
                    && string(a.group_key)
                    && a.star_pos.iter().all(|v| v.is_finite())
            })
            && self
                .nodes
                .iter()
                .all(|n| string(n.label) && n.lat.is_finite() && n.lon.is_finite())
            && self
                .entities
                .iter()
                .all(|e| string(e.label) && e.pos.iter().all(|v| v.is_finite()))
    }
    pub fn view(&self) -> NgFrameView {
        NgFrameView {
            header: &self.header,
            arcs: self.arcs.as_ptr(),
            arc_count: self.arcs.len() as u32,
            nodes: self.nodes.as_ptr(),
            node_count: self.nodes.len() as u32,
            apps: self.apps.as_ptr(),
            app_count: self.apps.len() as u32,
            star_entities: self.entities.as_ptr(),
            star_entity_count: self.entities.len() as u32,
            star_edges: self.edges.as_ptr(),
            star_edge_count: self.edges.len() as u32,
            strings: self.strings.as_ptr(),
            strings_len: self.strings.len() as u32,
        }
    }
}
