use super::{Engine, Key};
use ng_proto::IfaceKind;
use std::collections::BTreeMap;

const NAT_WINDOW_US: u64 = 2_000_000;
const MAX_PENDING: usize = 8192;

pub(super) struct Pending {
    first: u64,
    seconds: BTreeMap<u64, [u64; 3]>,
}

impl Engine {
    pub(super) fn note_forwarded(&mut self, key: Key, now: u64) {
        let remote = (key.proto, key.remote);
        if self.bridges.len() < MAX_PENDING || self.bridges.contains_key(&remote) {
            self.bridges.insert(remote, now);
        }
        let matches: Vec<_> = self
            .pending_nat
            .iter()
            .filter(|(k, p)| {
                (k.proto, k.remote) == remote && now.abs_diff(p.first) <= NAT_WINDOW_US
            })
            .map(|(k, _)| *k)
            .collect();
        for key in matches {
            if let Some(f) = self.flows.get_mut(&key)
                && f.row.confidence == 0
            {
                f.row.nat_copy = true;
                self.resolve_pending(key, true);
            }
        }
    }

    pub(super) fn account_packet(
        &mut self,
        key: Key,
        now: u64,
        bytes: u32,
        out: bool,
        new: bool,
        kind: Option<IfaceKind>,
    ) {
        let f = self.flows.get_mut(&key).expect("packet belongs to a flow");
        let candidate = matches!(
            kind,
            Some(IfaceKind::Ethernet | IfaceKind::Wifi | IfaceKind::Cellular)
        ) && f.row.confidence == 0
            && f.row.pid <= 0;
        if candidate
            && self
                .bridges
                .get(&(key.proto, key.remote))
                .is_some_and(|t| now.abs_diff(*t) <= NAT_WINDOW_US)
        {
            f.row.nat_copy = true;
        }
        let bytes = u64::from(bytes);
        if f.row.nat_copy {
            self.nat_copy_bytes += bytes;
            self.resolve_pending(key, true);
            return;
        }
        let amounts = [
            if out { bytes } else { 0 },
            if out { 0 } else { bytes },
            u64::from(new),
        ];
        if candidate
            && now.saturating_sub(f.row.first_seen_us) <= NAT_WINDOW_US
            && (self.pending_nat.len() < MAX_PENDING || self.pending_nat.contains_key(&key))
        {
            let pending = self.pending_nat.entry(key).or_insert_with(|| Pending {
                first: now,
                seconds: BTreeMap::new(),
            });
            let bucket = pending.seconds.entry(now / 1_000_000).or_default();
            for (total, delta) in bucket.iter_mut().zip(amounts) {
                *total += delta;
            }
            return;
        }
        let app = f.row.app_id;
        let country = f.row.country.clone();
        self.resolve_pending(key, false);
        self.add_totals(now, app, country.as_deref(), amounts);
    }

    pub(super) fn resolve_pending(&mut self, key: Key, copy: bool) {
        let Some(pending) = self.pending_nat.remove(&key) else {
            return;
        };
        let row = &self.flows[&key].row;
        let app = row.app_id;
        let country = row.country.clone();
        for (second, amounts) in pending.seconds {
            if copy {
                self.nat_copy_bytes += amounts[0] + amounts[1];
            } else {
                self.add_totals(second * 1_000_000, app, country.as_deref(), amounts);
            }
        }
    }

    pub(super) fn settle_pending_nat(&mut self, now: u64, all: bool) {
        self.bridges
            .retain(|_, ts| now.saturating_sub(*ts) <= NAT_WINDOW_US);
        if self.pending_nat.is_empty() {
            return;
        }
        let expired: Vec<_> = self
            .pending_nat
            .iter()
            .filter(|(_, p)| all || now.saturating_sub(p.first) > NAT_WINDOW_US)
            .map(|(k, _)| *k)
            .collect();
        for key in expired {
            self.resolve_pending(key, false);
        }
    }

    fn add_totals(&mut self, now: u64, app: u32, country: Option<&str>, amounts: [u64; 3]) {
        let [up, down, _] = amounts;
        self.total_up += up;
        self.total_down += down;
        self.baseline.record_traffic(now, app, country, up + down);
        if self.store.as_ref().is_some_and(|s| !s.read_only)
            && self.settings["retentionDays"].as_u64().unwrap_or(7) > 0
        {
            let m = self
                .minutes
                .entry((
                    now / 60_000_000,
                    app,
                    country.unwrap_or_default().to_owned(),
                ))
                .or_default();
            for (total, delta) in m.iter_mut().zip(amounts) {
                *total += delta;
            }
        }
        if up > 0 {
            let sec = now / 1_000_000;
            let slots = self.upload.entry(app).or_default();
            if let Some(last) = slots.back_mut()
                && last.0 == sec
            {
                last.1 += up;
                return;
            }
            let index = slots.partition_point(|(s, _)| *s < sec);
            if let Some(slot) = slots.get_mut(index)
                && slot.0 == sec
            {
                slot.1 += up;
            } else {
                slots.insert(index, (sec, up));
            }
            let newest = slots.back().unwrap().0;
            while slots
                .front()
                .is_some_and(|(s, _)| s.saturating_add(60) <= newest)
            {
                slots.pop_front();
            }
        }
    }
}
