use super::{Engine, FlowRow};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

type Route = Result<Value, (&'static str, String)>;
fn bad(message: impl Into<String>) -> (&'static str, String) {
    ("bad_request", message.into())
}
fn missing(name: &str) -> (&'static str, String) {
    ("not_found", name.into())
}
fn internal(message: String) -> (&'static str, String) {
    if message == "read_only" {
        ("read_only", message)
    } else {
        ("internal", message)
    }
}
fn envelope(result: Route) -> String {
    match result {
        Ok(result) => json!({"ok":true,"result":result}),
        Err((code, message)) => json!({"ok":false,"error":{"code":code,"message":message}}),
    }
    .to_string()
}
fn request(s: &str) -> Result<(String, Value), (&'static str, String)> {
    if s.len() > 1024 * 1024 {
        return Err(bad("request exceeds 1 MiB"));
    }
    let v: Value = serde_json::from_str(s).map_err(|_| bad("expected JSON"))?;
    let op = v["op"].as_str().ok_or_else(|| bad("missing operation"))?;
    let args = v.get("args").cloned().unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return Err(bad("args must be an object"));
    }
    Ok((op.to_string(), args))
}
fn number(args: &Value, key: &str) -> Result<u64, (&'static str, String)> {
    args[key]
        .as_u64()
        .ok_or_else(|| bad(format!("missing {key}")))
}
pub(crate) fn watch_countries(p: &Value) -> BTreeSet<String> {
    p["watchCountries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_ascii_uppercase)
        .collect()
}
fn rank(s: &str) -> u8 {
    match s {
        "high" => 3,
        "medium" => 2,
        "low" => 1,
        _ => 0,
    }
}
fn filtered(f: &FlowRow, a: &Value) -> bool {
    let text = a["text"].as_str().unwrap_or("").to_ascii_lowercase();
    a["appId"].as_u64().is_none_or(|id| id == f.app_id as u64)
        && a["country"]
            .as_str()
            .is_none_or(|v| f.country.as_deref() == Some(v))
        && a["proto"]
            .as_str()
            .is_none_or(|v| f.proto.eq_ignore_ascii_case(v))
        && a["minRisk"]
            .as_str()
            .is_none_or(|v| rank(&f.risk) >= rank(v))
        && match a["state"].as_str() {
            Some("ended") => f.ended,
            Some("active") => !f.ended,
            _ => true,
        }
        && (text.is_empty()
            || f.app.to_ascii_lowercase().contains(&text)
            || f.host.as_deref().unwrap_or("").contains(&text)
            || f.remote_ip.to_string().contains(&text)
            || f.country
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase()
                .contains(&text))
}

impl Engine {
    pub fn query(&self, s: &str) -> String {
        envelope(request(s).and_then(|(op, a)| self.query_op(&op, &a)))
    }
    fn query_op(&self, op: &str, a: &Value) -> Route {
        Ok(match op {
            "status.get" | "diag.stats" => {
                json!({"source":self.source,"sourceStatus":self.status,"nowUs":self.now,"flows":self.flows.len(),"packets":self.packets,"bytesUp":self.total_up,"bytesDown":self.total_down,"flowsEvicted":self.evicted,"storeError":self.history_error,"readOnly":self.store.as_ref().is_some_and(|s|s.read_only)})
            }
            "geo.status" => {
                let [city, asn, fallback] = self.geo.status();
                json!({"city":city,"asn":asn,"fallback":fallback})
            }
            "settings.get" => self.settings.clone(),
            "flows.list" => self.page(a)?,
            "export.flows" => {
                if a["scope"].as_str().unwrap_or("live") != "live" {
                    return Err(bad("expected live scope"));
                }
                let path = a["path"]
                    .as_str()
                    .ok_or_else(|| bad("missing output path"))?;
                let format = a["format"].as_str().ok_or_else(|| bad("missing format"))?;
                let rows = self
                    .by_id
                    .values()
                    .filter_map(|key| self.flows.get(key))
                    .map(|f| &f.row)
                    .filter(|r| filtered(r, &a["filter"]));
                json!({"rows":crate::export::export(Path::new(path),format,rows).map_err(bad)?})
            }
            "flows.get" => {
                let id = number(a, "flowId")?;
                json!(
                    self.by_id
                        .get(&id)
                        .and_then(|key| self.flows.get(key))
                        .map(|f| &f.row)
                        .ok_or_else(|| missing("flow"))?
                )
            }
            "apps.list" | "apps.get" => {
                let mut apps: BTreeMap<u32, (&str, f64, f64, usize)> = BTreeMap::new();
                for f in self.flows.values() {
                    let r = &f.row;
                    let entry = apps.entry(r.app_id).or_insert((&r.app, 0., 0., 0));
                    entry.1 += r.up_bps;
                    entry.2 += r.down_bps;
                    entry.3 += 1;
                }
                let mut rows:Vec<Value>=apps.into_iter().map(|(id,(app,up,down,flows))|json!({"appId":id,"app":app,"upBps":up,"downBps":down,"flows":flows,"colorIndex":id.saturating_sub(1)%24})).collect();
                rows.sort_by(|a, b| {
                    (b["upBps"].as_f64().unwrap_or(0.) + b["downBps"].as_f64().unwrap_or(0.))
                        .total_cmp(
                            &(a["upBps"].as_f64().unwrap_or(0.)
                                + a["downBps"].as_f64().unwrap_or(0.)),
                        )
                });
                if op == "apps.get" {
                    let id = number(a, "appId")?;
                    rows.into_iter()
                        .find(|v| v["appId"] == id)
                        .ok_or_else(|| missing("app"))?
                } else {
                    json!(rows)
                }
            }
            "countries.top" => {
                let mut groups = BTreeMap::new();
                for f in self.flows.values() {
                    if let Some(s) = &f.row.country {
                        let g = groups.entry(s).or_insert((0., 0., 0));
                        g.0 += f.row.up_bps;
                        g.1 += f.row.down_bps;
                        g.2 += 1;
                    }
                }
                let mut rows: Vec<_> = groups.into_iter().collect();
                rows.sort_by(|a, b| (b.1.0 + b.1.1).total_cmp(&(a.1.0 + a.1.1)));
                json!(rows.into_iter().take(a["limit"].as_u64().unwrap_or(10).min(20) as usize).map(|(s,(up,down,flows))|json!({"iso":s,"name":s,"up":up,"down":down,"flows":flows})).collect::<Vec<_>>())
            }
            "alerts.list" => {
                let mut alerts = self
                    .alerts
                    .values()
                    .filter(|v| {
                        a["category"].as_str().is_none_or(|s| v["category"] == s)
                            && a["status"].as_str().is_none_or(|s| v["status"] == s)
                    })
                    .collect::<Vec<_>>();
                alerts.sort_by_key(|v| std::cmp::Reverse(v["lastSeenUs"].as_u64()));
                let total = alerts.len();
                let rows = alerts
                    .into_iter()
                    .skip(a["offset"].as_u64().unwrap_or(0) as usize)
                    .take(a["limit"].as_u64().unwrap_or(100).min(200) as usize)
                    .collect::<Vec<_>>();
                json!({"total":total,"rows":rows})
            }
            "alerts.get" => {
                let id = number(a, "alertId")?;
                self.alerts
                    .values()
                    .find(|v| v["alertId"] == id)
                    .cloned()
                    .ok_or_else(|| missing("alert"))?
            }
            "trust.list" => json!(self.trust),
            "activity.recent" => {
                let seconds = a["seconds"].as_u64().unwrap_or(300).min(3600);
                json!(
                    self.activity
                        .iter()
                        .filter(|v| v["tsUs"].as_u64().unwrap_or(0)
                            >= self.now.saturating_sub(seconds * 1_000_000))
                        .collect::<Vec<_>>()
                )
            }
            "history.minutes" => {
                if let Some(s) = &self.store {
                    s.minutes(
                        a["fromUs"].as_u64().unwrap_or(0),
                        a["toUs"].as_u64().unwrap_or(self.now),
                        a["groupBy"].as_str().unwrap_or("app"),
                    )
                    .map_err(internal)?
                } else {
                    json!([])
                }
            }
            "trackers.lists" => self.lists.summary(),
            _ => return Err(("unknown_op", op.into())),
        })
    }
    fn page(&self, a: &Value) -> Route {
        let offset = a["offset"].as_u64().unwrap_or(0) as usize;
        let limit = a["limit"].as_u64().unwrap_or(100).min(500) as usize;
        let mut snapshots = self.snapshots.borrow_mut();
        snapshots.retain(|(_, time, _)| self.now.saturating_sub(*time) < 30_000_000);
        let id = if let Some(id) = a["snapshot"].as_u64() {
            id
        } else {
            let mut rows = self.flow_rows();
            rows.retain(|f| filtered(f, &a["filter"]));
            let key = a["sort"]["key"].as_str().unwrap_or("id");
            let desc = a["sort"]["desc"].as_bool().unwrap_or(false);
            rows.sort_by(|x, y| {
                let order = match key {
                    "rate" => (x.up_bps + x.down_bps).total_cmp(&(y.up_bps + y.down_bps)),
                    "bytes" => (x.bytes_up + x.bytes_down).cmp(&(y.bytes_up + y.bytes_down)),
                    "lastSeen" => x.last_seen_us.cmp(&y.last_seen_us),
                    "app" => x.app.cmp(&y.app),
                    "host" => x.host.cmp(&y.host),
                    "country" => x.country.cmp(&y.country),
                    "risk" => x.score.cmp(&y.score),
                    _ => x.flow_id.cmp(&y.flow_id),
                };
                (if desc { order.reverse() } else { order }).then_with(|| x.flow_id.cmp(&y.flow_id))
            });
            let id = self.next_snapshot.get();
            self.next_snapshot.set(id + 1);
            if snapshots.len() >= 4 {
                snapshots.pop_front();
            }
            snapshots.push_back((id, self.now, rows.into_iter().map(|r| r.flow_id).collect()));
            id
        };
        let (_, _, ids) = snapshots
            .iter()
            .find(|(k, _, _)| *k == id)
            .ok_or_else(|| missing("snapshot"))?;
        let rows = ids
            .iter()
            .skip(offset)
            .take(limit)
            .map(|id| {
                self.by_id
                    .get(id)
                    .and_then(|k| self.flows.get(k))
                    .map_or_else(|| json!({"flowId":id,"ended":true}), |f| json!(f.row))
            })
            .collect::<Vec<_>>();
        Ok(json!({"snapshot":id,"total":ids.len(),"rows":rows}))
    }
    pub fn command(&mut self, s: &str) -> String {
        envelope(request(s).and_then(|(op, a)| self.command_op(&op, &a)))
    }
    fn command_op(&mut self, op: &str, a: &Value) -> Route {
        match op {
            "apps.set_hidden" => {
                let id = number(a, "appId")? as u32;
                let hidden = a["hidden"]
                    .as_bool()
                    .ok_or_else(|| bad("missing hidden flag"))?;
                if hidden {
                    self.hidden.insert(id);
                } else {
                    self.hidden.remove(&id);
                }
            }
            "view.set_focus" => {
                self.focus = if a["appId"].is_null() {
                    None
                } else {
                    Some(number(a, "appId")? as u32)
                };
            }
            "view.set_search" => {
                self.search = a["text"]
                    .as_str()
                    .ok_or_else(|| bad("missing search text"))?
                    .to_lowercase();
            }
            "settings.set" => {
                let patch = a["patch"].as_object().ok_or_else(|| bad("missing patch"))?;
                let mut updated = self.settings.clone();
                for (k, v) in patch {
                    match k.as_str() {
                        "retentionDays" if v.as_u64().is_some_and(|d| d <= 90) => {}
                        "recordHostnames" if v.is_boolean() => {}
                        "sensitivity"
                            if v.as_str()
                                .is_some_and(|s| ["low", "standard", "high"].contains(&s)) => {}
                        "watchCountries"
                            if v.as_array().is_some_and(|a| {
                                a.len() <= 256
                                    && a.iter().all(|e| {
                                        e.as_str().is_some_and(|s| s.len() == 2 && s.is_ascii())
                                    })
                            }) => {}
                        _ => return Err(bad(format!("invalid setting {k}"))),
                    }
                    updated[k] = v.clone();
                }
                if let Some(store) = &self.store {
                    store.pref("settings", &updated).map_err(internal)?;
                }
                self.watch = watch_countries(&updated);
                self.settings = updated;
            }
            "trust.add" | "trust.remove" => {
                let mut rules = self.trust.clone();
                if op == "trust.add" {
                    let mut rule: crate::rules::TrustRule =
                        serde_json::from_value(a.clone()).map_err(|_| bad("invalid trust rule"))?;
                    if !rule.valid() || rules.len() >= 10000 {
                        return Err(bad("invalid trust scope or capacity"));
                    }
                    rule.rule_id = self.next_rule;
                    rules.push(rule);
                } else {
                    let id = number(a, "ruleId")?;
                    if !rules.iter().any(|r| r.rule_id == id) {
                        return Err(missing("trust rule"));
                    }
                    rules.retain(|r| r.rule_id != id);
                }
                if let Some(store) = &self.store {
                    store.pref("trust", &json!(rules)).map_err(internal)?;
                }
                self.trust = rules;
                self.next_rule += 1;
                if let Some(id) = a["alertId"].as_u64() {
                    for alert in self.alerts.values_mut().filter(|v| v["alertId"] == id) {
                        alert["status"] = json!("trusted");
                    }
                }
            }
            "alerts.ack" | "alerts.mute" => {
                let ids = a["ids"].as_array().ok_or_else(|| bad("missing ids"))?;
                if ids.len() > 1000 || ids.iter().any(|v| !v.is_u64()) {
                    return Err(bad("invalid alert ids"));
                }
                for alert in self
                    .alerts
                    .values_mut()
                    .filter(|v| ids.contains(&v["alertId"]))
                {
                    alert["status"] = json!(if op == "alerts.ack" {
                        "acknowledged"
                    } else {
                        "muted"
                    });
                }
            }
            "trackers.import"
            | "trackers.apply_update"
            | "trackers.set_enabled"
            | "trackers.remove" => {
                let mut next = self.lists.clone();
                let result = next.change(op, a).map_err(bad)?;
                if let Some(store) = &self.store {
                    store.pref("trackers", &json!(next)).map_err(internal)?;
                }
                self.lists = next;
                self.advance(self.now);
                return Ok(result);
            }
            "geo.install_archive" => {
                let (dir, fallback) = self
                    .geo_paths
                    .clone()
                    .ok_or_else(|| bad("no geographic database directory configured"))?;
                let path = Path::new(
                    a["path"]
                        .as_str()
                        .ok_or_else(|| bad("missing archive path"))?,
                );
                let edition = a["edition"]
                    .as_str()
                    .ok_or_else(|| bad("missing edition"))?;
                let file = std::fs::File::open(path).map_err(|e| bad(e.to_string()))?;
                if !file.metadata().map_err(|e| bad(e.to_string()))?.is_file() {
                    return Err(bad("expected a regular file"));
                }
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|_| bad("system clock unavailable"))?
                    .as_secs();
                ng_geo::install_maxmind_archive(file, edition, &dir, now).map_err(bad)?;
                self.load_geo(&dir, fallback.as_deref()).map_err(internal)?;
            }
            "geo.import_mmdb" => {
                let (dir, fallback) = self
                    .geo_paths
                    .clone()
                    .ok_or_else(|| bad("no geographic database directory configured"))?;
                let source = Path::new(a["path"].as_str().ok_or_else(|| bad("missing path"))?);
                ng_geo::import_mmdb(source, &dir).map_err(bad)?;
                self.load_geo(&dir, fallback.as_deref()).map_err(internal)?;
            }
            "data.clear_all" => {
                if let Some(store) = &mut self.store {
                    store.clear().map_err(internal)?;
                }
                let mut fresh = Self::new();
                fresh.store = self.store.take();
                fresh.source = self.source.clone();
                fresh.status = self.status.clone();
                fresh.locals = std::mem::take(&mut self.locals);
                std::mem::swap(self, &mut fresh);
            }
            _ => return Err(("unknown_op", op.into())),
        }
        self.advance(self.now);
        Ok(json!({}))
    }
}
