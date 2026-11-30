//! Sparse minute buckets for the 5-minute and 1-hour views. Record byte deltas
//! during live publication too, so switching view needs no warm-up.
use super::{PlaceKey, ServiceKey};
use foldhash::HashMap;
use ng_engine::FlowRow;
use std::collections::{BTreeSet, VecDeque};
use std::net::IpAddr;

const MINUTE: u64 = 60_000_000;
const MAX_ROUTES: usize = 32_768;
// Allows one publication of churn at the engine's 100,000 live-flow cap.
const MAX_FLOWS: usize = 200_000;
type Route = (u32, u64, u64, IpAddr);
#[derive(Default)]
struct Counter {
    first: u64,
    up: u64,
    down: u64,
    seen: u64,
    route: Option<Route>,
}
#[derive(Default)]
struct Slot {
    id: u64,
    counter: Counter,
}
// Ordinarily flow IDs occupy one dense range. Indexing their byte counters
// directly gives the ordered traversal consecutive reads. Keep colliding IDs
// in a map for workloads mixing long-lived flows with rapid connection churn.
#[derive(Default)]
struct Counters {
    dense: Vec<Slot>,
    overflow: HashMap<u64, Counter>,
    count: usize,
}
impl Counters {
    fn reserve(&mut self, n: usize) {
        let size = n.clamp(32, MAX_FLOWS).next_power_of_two();
        if size <= self.dense.len() {
            return;
        }
        let old = std::mem::take(&mut self.dense);
        self.dense.resize_with(size, Slot::default);
        for Slot { id, counter } in old.into_iter().filter(|s| s.counter.seen != 0) {
            self.dense[id as usize & (size - 1)] = Slot { id, counter };
        }
    }
    fn get(&mut self, id: u64) -> Option<&mut Counter> {
        let size = self.dense.len();
        if size != 0 {
            let slot = &mut self.dense[id as usize & (size - 1)];
            if slot.counter.seen != 0 && slot.id == id {
                return Some(&mut slot.counter);
            }
            if slot.counter.seen == 0 {
                if let Some(c) = self.overflow.remove(&id) {
                    slot.counter = c;
                } else if self.count < MAX_FLOWS {
                    self.count += 1;
                } else {
                    return None;
                }
                slot.id = id;
                return Some(&mut slot.counter);
            }
        }
        if self.count >= MAX_FLOWS {
            return self.overflow.get_mut(&id);
        }
        Some(self.overflow.entry(id).or_insert_with(|| {
            self.count += 1;
            Counter::default()
        }))
    }
    fn retain_since(&mut self, tick: u64) {
        let mut kept = 0;
        for slot in &mut self.dense {
            if slot.counter.seen != 0 && slot.counter.seen >= tick {
                kept += 1;
            } else if slot.counter.seen != 0 {
                *slot = Slot::default();
            }
        }
        self.overflow.retain(|_, c| c.seen >= tick);
        self.count = kept + self.overflow.len();
    }
}
struct Bucket {
    minute: u64,
    up: u64,
    down: u64,
}
struct Totals {
    row: FlowRow,
    bytes: VecDeque<Bucket>,
    updated: u64,
    count_tick: u64,
    active: u32,
}
fn route_metadata(row: &FlowRow) -> FlowRow {
    let mut route = row.clone();
    // Minute buckets need rendered endpoint and application metadata. Discard
    // per-connection identity, local addressing, transport counters and names.
    route.flow_id = 0;
    route.pid = 0;
    route.local_ip = std::net::Ipv4Addr::UNSPECIFIED.into();
    route.local_port = 0;
    if !row.remote_ip.is_loopback() || row.proxy_app_id.is_some() {
        route.remote_port = 0;
    }
    route.pkts_up = 0;
    route.pkts_down = 0;
    route.bytes_up = 0;
    route.bytes_down = 0;
    route.launched_by = None;
    route.host = None;
    route.rtt_us = None;
    route.linked_flow_id = None;
    route
}
#[derive(Default)]
pub(super) struct Windows {
    counters: Counters,
    routes: HashMap<Route, Totals>,
    ordered: BTreeSet<(u64, Route)>,
    tick: u64,
    minute: u64,
}
impl Windows {
    pub(super) fn reserve(&mut self, count: usize) {
        self.counters.reserve(count);
    }
    pub(super) fn begin(&mut self, now: u64) {
        self.tick = self.tick.wrapping_add(1);
        let minute = now / MINUTE;
        if self.minute != minute {
            self.counters.retain_since(self.tick.saturating_sub(1));
            self.routes
                .retain(|_, r| minute.saturating_sub(r.updated / MINUTE) < 60);
            self.ordered.clear();
            self.minute = minute;
        }
    }
    pub(super) fn observe(&mut self, r: &FlowRow, count_active: bool) {
        let Some(c) = self.counters.get(r.flow_id) else {
            return;
        };
        c.seen = self.tick;
        if c.first != r.first_seen_us {
            c.first = r.first_seen_us;
            c.up = 0;
            c.down = 0;
            c.route = None;
        }
        let up = r.bytes_up.saturating_sub(c.up);
        let down = r.bytes_down.saturating_sub(c.down);
        c.up = r.bytes_up;
        c.down = r.bytes_down;
        if up == 0 && down == 0 && !count_active {
            return;
        }
        if up != 0 || down != 0 {
            let Some(place) = PlaceKey::from_row(r) else {
                return;
            };
            let key = (
                r.app_id,
                place.id(),
                ServiceKey::from_row(r).id(),
                r.remote_ip,
            );
            c.route = Some(key);
            let minute = r.last_seen_us / MINUTE;
            if self.minute.saturating_sub(minute) >= 60 {
                return;
            }
            if self.routes.len() >= MAX_ROUTES && !self.routes.contains_key(&key) {
                // Maintain the eviction index only under capacity pressure.
                if self.ordered.is_empty() {
                    self.ordered
                        .extend(self.routes.iter().map(|(&k, r)| (r.updated, k)));
                }
                if let Some((_, old)) = self.ordered.pop_first() {
                    self.routes.remove(&old);
                }
            }
            let route = self.routes.entry(key).or_insert_with(|| Totals {
                row: route_metadata(r),
                bytes: VecDeque::new(),
                updated: 0,
                count_tick: 0,
                active: 0,
            });
            let indexed = !self.ordered.is_empty();
            if indexed {
                self.ordered.remove(&(route.updated, key));
            }
            route.updated = route.updated.max(r.last_seen_us);
            if indexed {
                self.ordered.insert((route.updated, key));
            }
            route.row.first_seen_us = route.row.first_seen_us.min(r.first_seen_us);
            route.row.last_seen_us = route.updated;
            route.row.privacy_score = route.row.privacy_score.max(r.privacy_score);
            if super::rank(&r.risk) > super::rank(&route.row.risk) {
                route.row.risk.clone_from(&r.risk);
            }
            while route
                .bytes
                .front()
                .is_some_and(|b| self.minute.saturating_sub(b.minute) >= 60)
            {
                route.bytes.pop_front();
            }
            // A slower connection can update the same route after a newer connection.
            let i = route.bytes.partition_point(|b| b.minute < minute);
            if route.bytes.get(i).is_none_or(|b| b.minute != minute) {
                route.bytes.insert(
                    i,
                    Bucket {
                        minute,
                        up: 0,
                        down: 0,
                    },
                );
            }
            let bucket = &mut route.bytes[i];
            bucket.up = bucket.up.saturating_add(up);
            bucket.down = bucket.down.saturating_add(down);
        }
        if count_active && let Some(route) = c.route.and_then(|id| self.routes.get_mut(&id)) {
            if route.count_tick != self.tick {
                route.count_tick = self.tick;
                route.active = 0;
            }
            route.active += u32::from(!r.ended);
        }
    }
    pub(super) fn end(&mut self) {
        if self.counters.count > MAX_FLOWS / 2 {
            self.counters.retain_since(self.tick);
        }
    }
    pub(super) fn rows(&self, window: u8) -> impl Iterator<Item = (&FlowRow, f32, f32, u32)> {
        let span = if window == 1 { 5 } else { 60 };
        let mut routes: Vec<_> = self.routes.iter().collect();
        routes.sort_unstable_by_key(|(key, _)| **key);
        routes.into_iter().filter_map(move |(_, route)| {
            let (mut up, mut down) = (0_u64, 0_u64);
            for b in route
                .bytes
                .iter()
                .rev()
                .take_while(|b| self.minute.saturating_sub(b.minute) < span)
            {
                up = up.saturating_add(b.up);
                down = down.saturating_add(b.down);
            }
            (up != 0 || down != 0).then_some((
                &route.row,
                up as f32 / (span * 60) as f32,
                down as f32 / (span * 60) as f32,
                if route.count_tick == self.tick {
                    route.active
                } else {
                    0
                },
            ))
        })
    }
}
