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
    #[serde(default)]
    daily: BTreeMap<u64, Daily>,
    #[serde(skip)]
    pub dirty: bool,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Daily {
    bytes: u64,
    countries: BTreeMap<String, DailyCountry>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct DailyCountry {
    bytes: u64,
    apps: Vec<u32>,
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
    /// Aggregate packet bytes and up to four distinct app IDs per country per UTC day.
    /// Four proves the country has exceeded the three-app rarity threshold.
    pub fn record_traffic(&mut self, ts: u64, app: u32, country: Option<&str>, bytes: u32) {
        let day = ts / crate::DAY;
        let newest = self
            .daily
            .last_key_value()
            .map(|(d, _)| *d)
            .unwrap_or(day)
            .max(day);
        if day.saturating_add(7) < newest {
            return;
        }
        self.daily.retain(|d, _| d.saturating_add(7) >= newest);
        let bucket = self.daily.entry(day).or_default();
        bucket.bytes = bucket.bytes.saturating_add(u64::from(bytes));
        if let Some(iso) = country
            && iso.len() == 2
            && iso.bytes().all(|b| b.is_ascii_uppercase())
        {
            let c = bucket.countries.entry(iso.to_owned()).or_default();
            c.bytes = c.bytes.saturating_add(u64::from(bytes));
            if c.apps.len() < 4 && !c.apps.contains(&app) {
                c.apps.push(app);
            }
        }
        self.dirty = true;
    }
    pub fn rare_countries(&self, now: u64) -> std::collections::BTreeSet<String> {
        let today = now / crate::DAY;
        let mut total: u128 = 0;
        let mut combined: BTreeMap<&str, DailyCountry> = BTreeMap::new();
        for (_, day) in self.daily.range(today.saturating_sub(7)..today) {
            total += u128::from(day.bytes);
            for (iso, stats) in &day.countries {
                let c = combined.entry(iso).or_default();
                c.bytes = c.bytes.saturating_add(stats.bytes);
                for &app in &stats.apps {
                    if c.apps.len() < 4 && !c.apps.contains(&app) {
                        c.apps.push(app);
                    }
                }
            }
        }
        if total == 0 {
            return Default::default();
        }
        ng_geo::country_codes()
            .filter(|iso| {
                combined
                    .get(*iso)
                    .is_none_or(|v| v.apps.len() <= 3 && u128::from(v.bytes) * 100 < total)
            })
            .map(str::to_owned)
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
