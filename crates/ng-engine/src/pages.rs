use crate::{Engine, FlowRow};
use serde::Serialize;
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) struct Snapshot {
    id: u64,
    created: Instant,
    created_us: u64,
    ids: Vec<u64>,
    first: u64,
    last: u64,
    sparse: Option<HashSet<u64>>,
    retired: HashMap<u64, Arc<FlowRow>>,
}
impl Snapshot {
    fn new(id: u64, now: u64, ids: Vec<u64>) -> Self {
        let first = ids.iter().copied().min().unwrap_or(u64::MAX);
        let last = ids.iter().copied().max().unwrap_or(0);
        let sparse = (!ids.is_empty() && last - first != ids.len() as u64 - 1)
            .then(|| ids.iter().copied().collect());
        Self {
            id,
            created: Instant::now(),
            created_us: now,
            ids,
            first,
            last,
            sparse,
            retired: HashMap::new(),
        }
    }
    fn valid(&self, now: u64) -> bool {
        now.saturating_sub(self.created_us) < 30_000_000
            && self.created.elapsed() < Duration::from_secs(30)
    }
    fn includes(&self, id: u64) -> bool {
        (self.first..=self.last).contains(&id)
            && self.sparse.as_ref().is_none_or(|ids| ids.contains(&id))
    }
}

fn ordered<'a, K>(
    rows: impl Iterator<Item = &'a FlowRow>,
    key: impl Fn(&'a FlowRow) -> K,
    compare: impl Fn(&K, &K) -> Ordering,
    desc: bool,
) -> Vec<u64> {
    let mut keys: Vec<_> = rows.map(|r| (key(r), r.flow_id)).collect();
    keys.sort_unstable_by(|(a, i), (b, j)| {
        let primary = if desc { compare(b, a) } else { compare(a, b) };
        primary.then_with(|| i.cmp(j))
    });
    keys.into_iter().map(|(_, id)| id).collect()
}

#[derive(Serialize)]
struct Page<'a> {
    snapshot: u64,
    total: usize,
    rows: Vec<&'a FlowRow>,
}
#[derive(Serialize)]
struct Reply<'a> {
    ok: bool,
    result: Page<'a>,
}

impl Engine {
    pub(super) fn expire_snapshots(&mut self) {
        self.snapshots.get_mut().retain(|s| s.valid(self.now));
    }

    pub(super) fn save_tombstone(&mut self, row: &FlowRow) {
        let mut ended = None;
        for snap in self.snapshots.get_mut() {
            if snap.valid(self.now) && snap.includes(row.flow_id) {
                let shared = ended.get_or_insert_with(|| {
                    let mut previous = row.clone();
                    previous.ended = true;
                    Arc::new(previous)
                });
                snap.retired.insert(row.flow_id, Arc::clone(shared));
            }
        }
    }
    fn sorted_ids(&self, args: &Value) -> Vec<u64> {
        let matches = crate::query::flow_filter(&args["filter"]);
        let rows = self.flows.values().map(|f| &*f.row).filter(|r| matches(r));
        let desc = args["sort"]["desc"].as_bool().unwrap_or(false);
        match args["sort"]["key"].as_str() {
            Some("rate") => ordered(rows, |r| r.up_bps + r.down_bps, f64::total_cmp, desc),
            Some("bytes") => ordered(
                rows,
                |r| r.bytes_up.saturating_add(r.bytes_down),
                Ord::cmp,
                desc,
            ),
            Some("lastSeen") => ordered(rows, |r| r.last_seen_us, Ord::cmp, desc),
            Some("app") => ordered(rows, |r| r.app.as_str(), Ord::cmp, desc),
            Some("host") => ordered(rows, |r| r.host.as_deref(), Ord::cmp, desc),
            Some("country") => ordered(rows, |r| r.country.as_deref(), Ord::cmp, desc),
            Some("risk") => ordered(rows, |r| r.score, Ord::cmp, desc),
            _ => ordered(rows, |r| r.flow_id, Ord::cmp, desc),
        }
    }
    pub(super) fn page_json(&self, args: &Value) -> Result<String, (&'static str, String)> {
        let offset = args["offset"].as_u64().unwrap_or(0) as usize;
        let limit = args["limit"].as_u64().unwrap_or(100).min(500) as usize;
        let mut snapshots = self.snapshots.borrow_mut();
        snapshots.retain(|s| s.valid(self.now));
        if let Some(id) = args["snapshot"].as_u64() {
            let index = snapshots
                .iter()
                .position(|s| s.id == id)
                .ok_or_else(|| ("not_found", "snapshot".to_owned()))?;
            let recent = snapshots.remove(index).unwrap();
            snapshots.push_back(recent);
        } else {
            let ids = self.sorted_ids(args);
            let id = self.next_snapshot.get();
            self.next_snapshot.set(id + 1);
            if snapshots.len() == 4 {
                snapshots.pop_front();
            }
            snapshots.push_back(Snapshot::new(id, self.now, ids));
        }
        let s = snapshots.back().unwrap();
        let rows = s
            .ids
            .iter()
            .skip(offset)
            .take(limit)
            .map(|id| {
                self.by_id
                    .get(id)
                    .and_then(|k| self.flows.get(k))
                    .map(|f| &*f.row)
                    .or_else(|| s.retired.get(id).map(Arc::as_ref))
                    .expect("snapshot row is live or retained")
            })
            .collect();
        serde_json::to_string(&Reply {
            ok: true,
            result: Page {
                snapshot: s.id,
                total: s.ids.len(),
                rows,
            },
        })
        .map_err(|e| ("internal", e.to_string()))
    }
}
