use crate::model::Flow;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Seen {
    pub first: u64,
    pub last: u64,
    pub flows: u64,
    pub bytes: u64,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Baseline {
    apps: BTreeMap<u32, BTreeMap<String, Seen>>,
    pub until: u64,
    #[serde(skip)]
    pub dirty: bool,
}
impl Baseline {
    pub fn ensure_started(&mut self, now: u64) {
        if self.until == 0 {
            self.until = now.saturating_add(7 * crate::DAY);
            self.dirty = true;
        }
    }
    pub fn first(&self, app: u32) -> Option<u64> {
        self.apps.get(&app)?.get("first").map(|s| s.first)
    }
    pub fn common(&self, app: u32, key: &str, now: u64) -> bool {
        self.apps
            .get(&app)
            .and_then(|m| m.get(key))
            .is_some_and(|s| {
                if key == "direct" {
                    s.flows >= 20
                } else {
                    s.first < self.until
                        || (s.flows >= 3 || s.bytes >= 1_000_000)
                            && now.saturating_sub(s.first) >= 3_600_000_000
                }
            })
    }
    pub fn rare_countries(&self, now: u64) -> std::collections::BTreeSet<String> {
        let mut countries: BTreeMap<&str, (u64, usize)> = BTreeMap::new();
        for app in self.apps.values() {
            for (key, s) in app
                .range("country:".to_string()..)
                .take_while(|(k, _)| k.starts_with("country:"))
            {
                if now.saturating_sub(s.last) > 7 * crate::DAY {
                    continue;
                }
                let x = countries.entry(&key[8..]).or_default();
                x.0 = x.0.saturating_add(s.bytes);
                x.1 += 1;
            }
        }
        let total = countries
            .values()
            .fold(0_u64, |a, (b, _)| a.saturating_add(*b));
        countries
            .into_iter()
            .filter(|(_, (bytes, apps))| *apps <= 3 && bytes.saturating_mul(100) < total)
            .map(|(s, _)| s.to_owned())
            .collect()
    }
    pub fn observe(&mut self, f: &mut Flow, now: u64) {
        let first = f.baseline_at.is_none();
        let bytes = f.row.bytes_up.saturating_add(f.row.bytes_down);
        let delta = bytes.saturating_sub(f.baseline_bytes);
        f.baseline_at = Some(now);
        f.baseline_bytes = bytes;
        if f.row.app_id == 0 || (!first && delta == 0) {
            return;
        }
        if self.apps.len() >= 20_000 && !self.apps.contains_key(&f.row.app_id) {
            return;
        }
        let app = self.apps.entry(f.row.app_id).or_default();
        let mut note = |key: String| {
            if app.len() >= 1024 && !app.contains_key(&key) {
                return;
            }
            let seen = app.entry(key).or_insert_with(|| Seen {
                first: f.row.first_seen_us,
                ..Default::default()
            });
            seen.last = seen.last.max(f.row.last_seen_us);
            seen.bytes = seen.bytes.saturating_add(delta);
            if first || seen.flows == 0 {
                seen.flows += 1;
            }
        };
        note("first".into());
        note(format!("port:{}", f.row.remote_port));
        if let Some(v) = &f.row.country {
            note(format!("country:{v}"));
        }
        if let Some(v) = f.row.asn {
            note(format!("asn:{v}"));
        }
        if let Some(v) = &f.row.registrable {
            note(format!("domain:{v}"));
        } else if f.row.host.is_none()
            && bytes >= 1024
            && now.saturating_sub(f.row.first_seen_us) >= 3_000_000
        {
            note("direct".into());
        }
        self.dirty = true;
    }
}
