use crate::layout::*;
use foldhash::{HashMap, HashMapExt};
use ng_engine::FlowRow;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::Arc;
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

#[derive(Default)]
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
    node_flags: u8,
    app_flags: u8,
}
#[derive(Default, Clone, Copy)]
struct RenderStyle {
    risk: u8,
    privacy: u8,
    flags: u8,
    node_flags: u8,
    app_flags: u8,
}
impl RenderStyle {
    fn from_row(row: &FlowRow, uncertain_place: bool, search: &str) -> Self {
        let mut flags = flag(aggregate::matches(row, search), NG_ARC_SEARCH_MATCH);
        if row.privacy_score > 0 && row.reasons.iter().any(|r| r == "TRACKER_DOMAIN") {
            flags |= NG_ARC_TRACKER;
        }
        flags |= match row.path.as_str() {
            "vpn" | "tunFakeIp" => NG_ARC_VIA_VPN,
            "proxy" | "privateRelay" => NG_ARC_VIA_PROXY,
            _ => 0,
        };
        if uncertain_place || row.location_uncertain {
            flags |= NG_ARC_LOCATION_UNCERTAIN;
        }
        Self {
            risk: rank(&row.risk),
            privacy: match row.privacy_score {
                70.. => 3,
                45.. => 2,
                25.. => 1,
                _ => 0,
            },
            node_flags: flag(row.dbip, NG_NODE_DBIP) | flag(row.anycast, NG_NODE_ANYCAST),
            app_flags: flag(row.reasons.iter().any(|r| r == "NEW_APP"), NG_APP_NEW_APP),
            flags,
        }
    }
}

impl Traffic {
    fn from_row(row: &FlowRow, up: f32, down: f32, count: u32, style: RenderStyle) -> Self {
        Self {
            up,
            down,
            count,
            first: Some(row.first_seen_us),
            last: row.last_seen_us,
            risk: style.risk,
            privacy: style.privacy,
            flags: style.flags,
            node_flags: style.node_flags,
            app_flags: style.app_flags,
        }
    }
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
        self.node_flags |= other.node_flags;
        self.app_flags |= other.app_flags;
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
fn flag(value: bool, mask: u8) -> u8 {
    if value { mask } else { 0 }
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
    route_hints: Vec<RouteHint>,
    cached_search: String,
    live_order: Vec<usize>,
    history_order: Vec<usize>,
    layout: StarLayout,
    sparks: HashMap<u32, Spark>,
    last_time: u64,
    pool: [Option<Arc<NgFrame>>; 4],
    next_buffer: usize,
    pool_misses: u64,
    spare: NgFrame,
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
fn in_flow_order<T: Copy>(
    range: Option<(u64, u64, usize)>,
    rows: impl Iterator<Item = T>,
    id: impl Fn(T) -> u64,
) -> Vec<Option<T>> {
    let Some((first, last, count)) = range else {
        return Vec::new();
    };
    let span = last.saturating_sub(first).saturating_add(1);
    if span <= count.saturating_mul(2) as u64 {
        let mut slots = vec![None; span as usize];
        for row in rows {
            slots[(id(row) - first) as usize] = Some(row);
        }
        slots
    } else {
        let mut ordered: Vec<_> = rows.map(|r| (id(r), r)).collect();
        ordered.sort_unstable_by_key(|(id, _)| *id);
        ordered.into_iter().map(|(_, r)| Some(r)).collect()
    }
}
type RouteId = (u32, u64, u64, IpAddr);
type Revision = (u64, u64);
#[derive(Clone, Copy, Default)]
struct RouteHint {
    revision: Revision,
    node: u64,
    service: u64,
    slot: u32,
    lan: bool,
    style: RenderStyle,
}
#[derive(Clone, Copy)]
struct Route<'a> {
    id: RouteId,
    row: &'a FlowRow,
    place: PlaceKey<'a>,
    service: ServiceKey<'a>,
    traffic: Traffic,
}
#[derive(Default)]
struct Groups<'a> {
    apps: HashMap<u32, App<'a>>,
    nodes: HashMap<u64, Node<'a>>,
    arcs: HashMap<(u32, u64), Traffic>,
    services: HashMap<u64, Service<'a>>,
    edges: HashMap<(u32, u64), Traffic>,
    endpoints: HashMap<(u64, IpAddr), (f32, [f32; 2])>,
    proxy_apps: HashSet<u32>,
}
impl<'a> Groups<'a> {
    fn collect(
        rows: impl Iterator<Item = (&'a FlowRow, f32, f32, u32, Revision)>,
        header: &mut NgFrameHeader,
        filter: FrameFilter<'_>,
        hints: &mut [RouteHint],
        order: &mut Vec<usize>,
        geometry: bool,
    ) -> Self {
        let previous = order.len();
        let mut g = Self::default();
        g.apps.reserve(previous.min(APPS));
        if geometry {
            g.nodes.reserve(previous.min(NODES));
            g.arcs.reserve(previous.min(ARCS));
            g.services.reserve(previous.min(ENTITIES));
            g.edges.reserve(previous.min(EDGES));
            g.endpoints.reserve(previous.min(ARCS));
        }
        // A busy endpoint often has many simultaneous sockets. Sum once per
        // route before distributing its traffic to the render groups.
        let mut routes: Vec<Route<'a>> = Vec::with_capacity(previous);
        let mut indices = HashMap::with_capacity(previous);
        let (hide, focus, search, show_lan, window) = filter;
        let now = header.engine_time_us;
        let live_us = match window {
            1 => 300_000_000,
            2 => 3_600_000_000,
            _ => 30_000_000,
        };
        header.time_window = window;
        if focus.is_some() {
            header.flags |= NG_FRAME_FOCUS_ACTIVE;
        }
        if !search.is_empty() {
            header.flags |= NG_FRAME_SEARCH_ACTIVE;
        }
        for (row, up, down, count, revision) in rows {
            let idle = now.saturating_sub(row.last_seen_us);
            if window == 0 && ((row.ended && idle >= 5_000_000) || idle >= live_us + 3_000_000) {
                continue;
            }
            let hint = if hints.is_empty() {
                None
            } else {
                let i = row.flow_id as usize & (hints.len() - 1);
                Some(&mut hints[i])
            };
            let known = hint.as_deref().and_then(|h| {
                if revision.0 == 0 || revision != h.revision {
                    return None;
                }
                let slot = h.slot as usize;
                let id = (row.app_id, h.node, h.service, row.remote_ip);
                routes
                    .get(slot)
                    .filter(|route| route.id == id)
                    .map(|_| (slot, h.lan, h.style))
            });
            let (slot, lan, style) = if let Some(known) = known {
                known
            } else {
                let Some(place) = PlaceKey::from_row(row) else {
                    continue;
                };
                let lan = place == PlaceKey::Lan;
                if lan && !show_lan {
                    continue;
                }
                let uncertain = matches!(place, PlaceKey::Unknown | PlaceKey::LocalProxy { .. });
                let service = ServiceKey::from_row(row);
                let checked = hint.as_deref().map(|h| h.slot as usize).filter(|&i| {
                    routes.get(i).is_some_and(|r| {
                        r.id.0 == row.app_id
                            && r.id.3 == row.remote_ip
                            && r.place == place
                            && r.service == service
                    })
                });
                let slot = checked.unwrap_or_else(|| {
                    let id = (row.app_id, place.id(), service.id(), row.remote_ip);
                    *indices.entry(id).or_insert_with(|| {
                        let slot = routes.len();
                        routes.push(Route {
                            id,
                            row,
                            place,
                            service,
                            traffic: Traffic::default(),
                        });
                        slot
                    })
                });
                let style = if geometry || hint.is_some() {
                    RenderStyle::from_row(row, uncertain, search)
                } else {
                    RenderStyle::default()
                };
                if let Some(h) = hint {
                    *h = RouteHint {
                        revision,
                        node: routes[slot].id.1,
                        service: routes[slot].id.2,
                        slot: slot as u32,
                        lan,
                        style,
                    };
                }
                (slot, lan, style)
            };
            if lan && !show_lan {
                continue;
            }
            if geometry && let Some(id) = row.proxy_app_id {
                g.proxy_apps.insert(id);
            }
            let totals = &mut routes[slot].traffic;
            if geometry {
                let t = Traffic::from_row(row, up, down, count, style);
                header.total_up_bps += t.up;
                header.total_down_bps += t.down;
                header.flows_active = header.flows_active.saturating_add(t.count);
                header.max_risk = header.max_risk.max(t.risk);
                totals.add(t);
            } else {
                // Windowed views still show the current application sparklines.
                // Keep the same grouping and summation order as the live view.
                totals.up += up;
                totals.down += down;
            }
        }
        // Most ticks change traffic on existing routes. Validate the previous
        // permutation before using it, so churn still reduces in exact ID order.
        if order.len() != routes.len() {
            order.clear();
            order.extend(0..routes.len());
        }
        if !order.is_sorted_by_key(|&i| routes[i].id) {
            order.sort_unstable_by_key(|&i| routes[i].id);
        }
        for &i in order.iter() {
            let Route {
                id: (app, node, id, remote),
                row,
                place,
                service,
                traffic: t,
            } = routes[i];
            g.apps
                .entry(app)
                .or_insert_with(|| App {
                    row,
                    t: Traffic::default(),
                })
                .t
                .add(t);
            if !geometry || hide.contains(&app) || focus.is_some_and(|x| app != x) {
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
    pub(crate) fn frame_pool_misses(&self) -> u64 {
        self.pool_misses
    }

    pub(crate) fn publish(
        &mut self,
        engine: &ng_engine::Engine,
        header: NgFrameHeader,
    ) -> Arc<NgFrame> {
        let available = (0..self.pool.len())
            .map(|offset| (self.next_buffer + offset) % self.pool.len())
            .find(|&i| {
                self.pool[i]
                    .as_ref()
                    .is_none_or(|f| Arc::strong_count(f) == 1)
            });
        let Some(index) = available else {
            self.pool_misses = self.pool_misses.saturating_add(1);
            return Arc::new(self.build_for_engine(engine, header));
        };
        let mut slot = self.pool[index].take().unwrap_or_default();
        let output = Arc::get_mut(&mut slot).expect("unpublished frame has no readers");
        self.spare = std::mem::take(output);
        *output = self.build_for_engine(engine, header);
        self.next_buffer = (index + 1) % self.pool.len();
        self.pool[index] = Some(Arc::clone(&slot));
        slot
    }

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
        let range = engine.frame_id_range();
        if let Some((_, _, count)) = range {
            self.windows.reserve(count);
            let n = count.clamp(32, 262_144).next_power_of_two();
            if n > self.route_hints.len() {
                self.route_hints.resize(n, RouteHint::default());
            }
        }
        let rows = engine.frame_rows_with_revision();
        let mut frame = if engine.frame_rows_in_id_order() {
            self.build_with_revision(rows, header, engine.frame_filter())
        } else {
            let ordered = in_flow_order(range, rows, |(r, _)| r.flow_id);
            self.build_with_revision(ordered.into_iter().flatten(), header, engine.frame_filter())
        };
        for app in &mut frame.apps {
            if let Some(rgb) = engine.app_color(app.app_id) {
                app.flags |= NG_APP_COLOR_OVERRIDE;
                app.color_override = rgb & 0x00ff_ffff;
            }
        }
        frame
    }
    #[cfg(test)]
    pub(crate) fn build<'a>(
        &mut self,
        rows: impl Iterator<Item = &'a FlowRow>,
        header: NgFrameHeader,
        filter: FrameFilter<'_>,
    ) -> NgFrame {
        self.build_with_revision(rows.map(|r| (r, (0, 0))), header, filter)
    }
    fn build_with_revision<'a>(
        &mut self,
        rows: impl Iterator<Item = (&'a FlowRow, Revision)>,
        mut header: NgFrameHeader,
        filter: FrameFilter<'_>,
    ) -> NgFrame {
        let now = header.engine_time_us;
        if self.cached_search != filter.2 {
            self.route_hints.fill(RouteHint::default());
            filter.2.clone_into(&mut self.cached_search);
        }
        let keep_legs = self.keep_proxy_legs;
        let selection = self.selection;
        if now < self.last_time {
            self.windows = windows::Windows::default();
            self.layout = StarLayout::default();
            self.sparks.clear();
            self.flow_arc = None;
        }
        self.last_time = now;
        let second = now / 1_000_000;
        self.sparks
            .retain(|_, s| second.saturating_sub(s.second) < 60);
        self.windows.begin(now, filter.4 != NG_WINDOW_LIVE);
        let live_rows = rows.filter(|(r, _)| !r.nat_copy).map(|(r, stamp)| {
            if selection == Selection::Flow(r.flow_id)
                && let Some(place) = PlaceKey::from_row(r)
            {
                self.flow_arc = Some(pair_id(r.app_id, place.id()));
            }
            self.windows.observe(r, filter.4 != 0);
            (
                r,
                r.up_bps as f32,
                r.down_bps as f32,
                u32::from(!r.ended),
                stamp,
            )
        });
        let (mut live_header, mut live_filter) = (header, filter);
        live_filter.4 = 0;
        let live = Groups::collect(
            live_rows.filter(|(r, ..)| keep_legs || !r.proxy_leg),
            &mut live_header,
            live_filter,
            &mut self.route_hints,
            &mut self.live_order,
            filter.4 == NG_WINDOW_LIVE,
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
                    .map(|(r, up, down, n)| (r, up, down, n, (0, 0)))
                    .filter(|(r, ..)| keep_legs || !r.proxy_leg),
                &mut header,
                filter,
                &mut [],
                &mut self.history_order,
                true,
            )
        };
        let NgFrame {
            mut apps,
            mut nodes,
            mut arcs,
            mut entities,
            mut edges,
            mut strings,
            ..
        } = std::mem::take(&mut self.spare);
        apps.clear();
        nodes.clear();
        arcs.clear();
        entities.clear();
        edges.clear();
        strings.clear();
        let mut strings = Strings {
            data: strings,
            refs: HashMap::new(),
        };
        let mut retained: Vec<_> = g
            .arcs
            .into_iter()
            .map(|((app, node), t)| (app, node, pair_id(app, node), t))
            .collect();
        let mut needed_apps = HashSet::new();
        let mut needed_nodes = HashSet::new();
        // If all groups fit, the final draw sort below is sufficient. Only
        // rank candidates by selection and risk when some might be excluded.
        let capped = retained.len() > ARCS || g.apps.len() > APPS || g.nodes.len() > NODES;
        if capped {
            let selected = |(app, node, id, _): &(u32, u64, u64, Traffic)| match selection {
                Selection::App(a) => *app == a,
                Selection::Node(n) => *node == n,
                Selection::Arc(a) => *id == a,
                Selection::Flow(_) => self.flow_arc == Some(*id),
                Selection::None => false,
            };
            retained.sort_unstable_by(|a, b| {
                selected(b)
                    .cmp(&selected(a))
                    .then_with(|| b.3.priority(a.3))
                    .then(a.2.cmp(&b.2))
            });
            let mut n = 0;
            retained.retain(|(app, node, _, _)| {
                if n == ARCS
                    || (needed_apps.len() == APPS && !needed_apps.contains(app))
                    || (needed_nodes.len() == NODES && !needed_nodes.contains(node))
                {
                    header.hidden_arc_count += 1;
                    return false;
                }
                needed_apps.insert(*app);
                needed_nodes.insert(*node);
                n += 1;
                true
            });
        }
        header.hidden_node_count = if capped {
            (g.nodes.len() - needed_nodes.len()) as u32
        } else {
            0
        };
        let mut app_list: Vec<_> = g.apps.into_iter().collect();
        app_list.sort_unstable_by(|a, b| b.1.t.rate().total_cmp(&a.1.t.rate()).then(a.0.cmp(&b.0)));
        if capped {
            for (id, _) in &app_list {
                if needed_apps.len() == APPS {
                    break;
                }
                needed_apps.insert(*id);
            }
        }
        let mut app_indices = HashMap::new();
        let mut hashes = Vec::new();
        apps.extend(
            app_list
                .into_iter()
                .filter(|(id, _)| !capped || needed_apps.contains(id))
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
                    let flags = a.t.app_flags
                        | flag(hide.contains(&id), NG_APP_HIDDEN)
                        | flag(header.source_kind == 2, NG_APP_SYNTHETIC)
                        | flag(focus == Some(id), NG_APP_FOCUSED)
                        | flag(g.proxy_apps.contains(&id), NG_APP_LOCAL_PROXY)
                        | flag(key.starts_with("comm:"), NG_APP_PROVISIONAL);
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
                }),
        );
        let mut places: Vec<_> = g
            .nodes
            .into_iter()
            .filter(|(id, _)| !capped || needed_nodes.contains(id))
            .collect();
        places.sort_unstable_by(|a, b| a.1.t.draw(b.1.t).then(a.0.cmp(&b.0)));
        let mut node_indices = HashMap::new();
        let live_us = match header.time_window {
            1 => 300_000_000,
            2 => 3_600_000_000,
            _ => 30_000_000,
        };
        nodes.extend(places.into_iter().enumerate().map(|(i, (id, n))| {
            node_indices.insert(id, i as u32);
            let t = n.t;
            let k = n.key.kind();
            let flags = t.node_flags
                | flag(
                    t.flags & NG_ARC_LOCATION_UNCERTAIN != 0,
                    NG_NODE_LOCATION_UNCERTAIN,
                )
                | flag(t.flags & NG_ARC_TRACKER != 0, NG_NODE_TRACKER)
                | flag(t.flags & NG_ARC_SEARCH_MATCH != 0, NG_NODE_SEARCH_MATCH)
                | flag(t.age(now) < 1.0, NG_NODE_NEW)
                | flag(now.saturating_sub(t.last) >= live_us, NG_NODE_CLOSING);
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
        }));
        if nodes.iter().any(|n| n.flags & NG_NODE_DBIP != 0) {
            header.flags |= NG_FRAME_GEO_FALLBACK;
        }
        retained.sort_unstable_by(|a, b| a.3.draw(b.3).then(a.2.cmp(&b.2)));
        arcs.extend(retained.into_iter().map(|(app, node, id, t)| {
            let slot = app_indices[&app];
            apps[slot as usize].arc_count += 1;
            let age_s = t.age(now);
            let flags = t.flags
                | flag(age_s < 1.0, NG_ARC_NEW)
                | flag(now.saturating_sub(t.last) >= live_us, NG_ARC_CLOSING);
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
        }));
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
        entities.extend(service_list.into_iter().enumerate().map(|(i, (id, s))| {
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
                flags: flag(t.flags & NG_ARC_TRACKER != 0, NG_STAR_TRACKER)
                    | flag(t.age(now) < 1.0, NG_STAR_NEW)
                    | flag(t.flags & NG_ARC_SEARCH_MATCH != 0, NG_STAR_SEARCH_MATCH),
                _reserved: 0,
                label: strings.label(&s.key.label()),
            }
        }));
        selected.sort_unstable_by_key(|(app, service, _)| (*app, *service));
        edges.extend(selected.into_iter().map(|(app, id, t)| NgStarEdge {
            app_slot: u32::from(app_indices[&app]),
            entity_index: service_indices[&id],
            up_bps: t.up,
            down_bps: t.down,
            risk: t.risk,
            flags: t.flags & (NG_ARC_VIA_PROXY | NG_ARC_TRACKER | NG_ARC_SEARCH_MATCH),
            _reserved: 0,
        }));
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
        self.header.magic == NG_FRAME_MAGIC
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
    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn vpn_globe_arcs(&self) -> usize {
        self.arcs
            .iter()
            .filter(|arc| {
                arc.flags & NG_ARC_VIA_VPN != 0
                    && self.nodes.get(arc.node_index as usize).is_some_and(|node| {
                        matches!(node.kind, NG_NODE_CITY | NG_NODE_COUNTRY | NG_NODE_GRID)
                    })
            })
            .count()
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
