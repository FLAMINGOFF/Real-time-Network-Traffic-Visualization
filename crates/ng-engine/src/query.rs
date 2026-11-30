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
fn history_range(args: &Value, default_to: u64) -> Result<(u64, u64), (&'static str, String)> {
    let time = |key: &str, default| match args.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_u64()
            .filter(|t| *t <= i64::MAX as u64)
            .ok_or_else(|| bad(format!("invalid {key}"))),
    };
    let from = time("fromUs", 0)?;
    let to = time("toUs", default_to)?;
    if from > to {
        return Err(bad("fromUs exceeds toUs"));
    }
    Ok((from, to))
}
pub(crate) fn watch_countries(p: &Value) -> BTreeSet<String> {
    p.get("watchlistCountries")
        .unwrap_or(&p["watchCountries"])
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
                json!({"source":self.source,"sourceStatus":self.status,"learningUntilUs":self.baseline.until,"helperStats":self.helper_stats,"capture":self.capture_info,"nowUs":self.now,"flows":self.flows.len(),"packets":self.packets,"bytesUp":self.total_up,"bytesDown":self.total_down,"flowsEvicted":self.evicted,"natCopyBytes":self.nat_copy_bytes,"storeError":self.history_error,"readOnly":self.store.as_ref().is_some_and(|s|s.read_only)})
            }
            "geo.status" => {
                let [city, asn, fallback] = self.geo.status();
                json!({"city":city,"asn":asn,"fallback":fallback,"slots":self.geo.details(self.geo_paths.as_ref().map(|(d,_)|d.as_path()))})
            }
            "settings.get" => self.settings.clone(),
            "search.suggest" => {
                let needle = a["text"].as_str().unwrap_or("").to_ascii_lowercase();
                let cap = a["limit"].as_u64().unwrap_or(10).min(20) as usize;
                let mut pairs = BTreeSet::new();
                if cap > 0 && !needle.is_empty() {
                    for row in self.frame_rows() {
                        let ip = row.remote_ip.to_string();
                        let asn = row.asn.map(|n| format!("AS{n}"));
                        for (kind, label) in [
                            ("app", Some(row.app.as_str())),
                            ("host", row.host.as_deref()),
                            ("country", row.country.as_deref()),
                            ("ip", Some(ip.as_str())),
                            ("asn", asn.as_deref()),
                        ] {
                            if let Some(label) = label
                                && label.to_ascii_lowercase().contains(&needle)
                            {
                                pairs.insert((kind, label.to_owned()));
                            }
                        }
                        if pairs.len() >= cap {
                            break;
                        }
                    }
                }
                json!(
                    pairs
                        .into_iter()
                        .take(cap)
                        .map(|(kind, label)| json!({"kind":kind,"label":label,"value":label}))
                        .collect::<Vec<_>>()
                )
            }
            "flows.list" => self.page(a)?,
            "export.flows" => {
                let path = Path::new(
                    a["path"]
                        .as_str()
                        .ok_or_else(|| bad("missing output path"))?,
                );
                let format = a["format"].as_str().ok_or_else(|| bad("missing format"))?;
                let scope = a["scope"].as_str().unwrap_or("live");
                if !matches!(scope, "live" | "history") {
                    return Err(bad("unknown export scope"));
                }
                let count = crate::export::export(path, format, |write| {
                    if scope == "history" {
                        if let Some(store) = &self.store {
                            store
                                .visit_history(
                                    a["fromUs"].as_u64().unwrap_or(0),
                                    a["toUs"].as_u64().unwrap_or(i64::MAX as u64),
                                    |row| {
                                        if filtered(row, &a["filter"]) {
                                            write(row).map_err(|e| e.to_string())?;
                                        }
                                        Ok(true)
                                    },
                                )
                                .map_err(std::io::Error::other)?;
                        }
                    } else {
                        for row in self.frame_rows().filter(|r| filtered(r, &a["filter"])) {
                            write(row)?;
                        }
                    }
                    Ok(())
                })
                .map_err(bad)?;
                json!({"rows":count})
            }
            "history.flows" => {
                let (from, to) = history_range(a, i64::MAX as u64)?;
                let mut rows = Vec::new();
                let mut count = 0;
                let skip = a["offset"].as_u64().unwrap_or(0);
                let limit = a["limit"].as_u64().unwrap_or(100).min(500);
                if let Some(store) = &self.store {
                    store
                        .visit_history(from, to, |row| {
                            if filtered(row, &a["filter"]) {
                                if count >= skip && count < skip.saturating_add(limit) {
                                    rows.push(row.clone());
                                }
                                count += 1;
                            }
                            Ok(true)
                        })
                        .map_err(internal)?;
                }
                json!({"total":count,"rows":rows})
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
                for f in self.flows.values().filter(|f| !f.row.nat_copy) {
                    let r = &f.row;
                    let entry = apps.entry(r.app_id).or_insert((&r.app, 0., 0., 0));
                    entry.1 += r.up_bps;
                    entry.2 += r.down_bps;
                    entry.3 += 1;
                }
                let mut rows:Vec<Value>=apps.into_iter().map(|(id,(app,up,down,flows))|json!({"appId":id,"app":app,"upBps":up,"downBps":down,"flows":flows,"colorIndex":id.saturating_sub(1)%24,"colorOverride":self.app_color(id).map(|rgb|format!("#{rgb:06X}")),"hidden":self.hidden.contains(&id)})).collect();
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
                for f in self.flows.values().filter(|f| !f.row.nat_copy) {
                    if let Some(s) = &f.row.country {
                        let g = groups.entry(s).or_insert((0., 0., 0));
                        g.0 += f.row.up_bps;
                        g.1 += f.row.down_bps;
                        g.2 += 1;
                    }
                }
                let mut rows: Vec<_> = groups.into_iter().collect();
                rows.sort_by(|a, b| (b.1.0 + b.1.1).total_cmp(&(a.1.0 + a.1.1)));
                json!(rows.into_iter().take(a["limit"].as_u64().unwrap_or(10).min(20) as usize).map(|(s,(up,down,flows))|json!({"iso":s,"name":ng_geo::country_name(s,&self.locale).unwrap_or(s),"up":up,"down":down,"flows":flows})).collect::<Vec<_>>())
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
                let (from, to) = history_range(a, self.now)?;
                let group = match a.get("groupBy") {
                    None => "app",
                    Some(v) => v
                        .as_str()
                        .filter(|s| matches!(*s, "app" | "country"))
                        .ok_or_else(|| bad("invalid groupBy"))?,
                };
                if let Some(s) = &self.store {
                    s.minutes(from, to, group).map_err(internal)?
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
            "apps.set_hidden" | "apps.set_color" => {
                let id = u32::try_from(number(a, "appId")?).map_err(|_| bad("invalid app id"))?;
                let group = self
                    .apps
                    .iter()
                    .find_map(|(group, value)| (*value == id).then_some(group))
                    .ok_or_else(|| missing("app"))?;
                let mut next = self.appearance.clone();
                let pref = next.entry(group.clone()).or_default();
                if op == "apps.set_hidden" {
                    pref.hidden = a["hidden"]
                        .as_bool()
                        .ok_or_else(|| bad("missing hidden flag"))?;
                } else {
                    pref.color = match a.get("rgb") {
                        Some(Value::Null) => None,
                        Some(Value::String(s))
                            if s.len() == 7
                                && s.starts_with('#')
                                && s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit) =>
                        {
                            Some(
                                u32::from_str_radix(&s[1..], 16)
                                    .map_err(|_| bad("invalid RGB color"))?,
                            )
                        }
                        _ => return Err(bad("expected #RRGGBB or null")),
                    };
                }
                let pref = pref.clone();
                if !pref.hidden && pref.color.is_none() {
                    next.remove(group);
                }
                if let Some(store) = &self.store {
                    store
                        .pref("app_appearance", &json!(next))
                        .map_err(internal)?;
                }
                self.appearance = next;
                if pref.hidden {
                    self.hidden.insert(id);
                } else {
                    self.hidden.remove(&id);
                }
                if let Some(color) = pref.color {
                    self.colors.insert(id, color);
                } else {
                    self.colors.remove(&id);
                }
            }
            "ui.user_idle" => {
                self.idle_secs = number(a, "idleS")?;
            }
            "ui.running_apps" => {
                let entries = a["apps"]
                    .as_array()
                    .filter(|v| v.len() <= 20_000)
                    .ok_or_else(|| bad("invalid running app list"))?;
                let mut next = std::collections::HashMap::new();
                for app in entries {
                    let pid = app["pid"]
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .filter(|n| *n > 0)
                        .ok_or_else(|| bad("invalid process id"))?;
                    let background = match app["activationPolicy"].as_str() {
                        Some("regular" | "accessory") => false,
                        Some("prohibited") => true,
                        _ => return Err(bad("invalid activation policy")),
                    };
                    next.insert(pid, background);
                }
                self.running = next;
                for (&pid, &b) in &self.running {
                    if let Some(p) = self.procs.get_mut(&pid) {
                        p.background = b;
                    }
                }
                let keys = self
                    .by_id
                    .values()
                    .filter_map(|k| {
                        let f = self.flows.get(k)?;
                        self.procs.contains_key(&f.row.pid).then_some((
                            *k,
                            f.row.pid,
                            f.row.confidence,
                        ))
                    })
                    .collect::<Vec<_>>();
                for (k, pid, confidence) in keys {
                    self.assign(k, pid, "", confidence);
                }
            }
            "baseline.relearn" => {
                let mut fresh = crate::baseline::Baseline::default();
                fresh.ensure_started(self.now);
                if let Some(store) = &self.store {
                    store.pref("learning", &json!(fresh)).map_err(internal)?;
                }
                self.baseline = fresh;
                self.rare_day = None;
                for f in self.flows.values_mut() {
                    f.baseline_at = None;
                    f.baseline_bytes = 0;
                }
            }
            "view.set_selection" => {
                self.selection = match a["kind"].as_str() {
                    Some("none") => None,
                    Some(kind @ ("app" | "node" | "arc" | "flow")) => {
                        Some((kind.to_owned(), number(a, "id")?))
                    }
                    _ => return Err(bad("invalid selection kind")),
                };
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
            "view.set_window" | "view.set" => {
                let window = match a.get("window").and_then(Value::as_str) {
                    Some("live") => 0,
                    Some("5m") => 1,
                    Some("1h") => 2,
                    None if op == "view.set" => self.window,
                    _ => return Err(bad("expected live, 5m or 1h")),
                };
                if let Some(value) = a.get("showLan") {
                    let enabled = value.as_bool().ok_or_else(|| bad("invalid showLan flag"))?;
                    self.settings["showLan"] = json!(enabled);
                }
                self.window = window;
            }
            "settings.set" => {
                let patch = a["patch"].as_object().ok_or_else(|| bad("missing patch"))?;
                let mut updated = self.settings.clone();
                for (k, v) in patch {
                    match k.as_str() {
                        "retentionDays" if v.as_u64().is_some_and(|d| d <= 90) => {}
                        "homeCountry"
                            if v.is_null()
                                || v.as_str().is_some_and(|s| {
                                    s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase())
                                }) => {}
                        "recordHostnames"
                        | "showLan"
                        | "notificationsEnabled"
                        | "mergeProxyTraffic"
                        | "loopbackCapture"
                            if v.is_boolean() => {}
                        "homeCityId"
                            if v.is_null()
                                || v.as_u64().is_some()
                                || v.as_str().is_some_and(|s| {
                                    !s.is_empty()
                                        && s.len() <= 128
                                        && !s.chars().any(char::is_control)
                                }) => {}
                        "extraBrowsers"
                            if v.as_array().is_some_and(|rows| {
                                rows.len() <= 256
                                    && rows.iter().all(|x| {
                                        x.as_str().is_some_and(|s| {
                                            !s.is_empty()
                                                && s.len() <= 255
                                                && s.bytes().all(|b| {
                                                    b.is_ascii_alphanumeric()
                                                        || matches!(b, b'.' | b'-')
                                                })
                                        })
                                    })
                            }) => {}
                        "interfaces"
                            if v == "all"
                                || v.as_array().is_some_and(|rows| {
                                    !rows.is_empty()
                                        && rows.len() <= 256
                                        && rows.iter().all(|x| {
                                            x.as_str().is_some_and(|s| {
                                                !s.is_empty()
                                                    && s.len() < 64
                                                    && !s.chars().any(char::is_control)
                                            })
                                        })
                                }) => {}
                        "sensitivity"
                            if v.as_str()
                                .is_some_and(|s| ["low", "standard", "high"].contains(&s)) => {}
                        "watchCountries" | "watchlistCountries"
                            if v.as_array().is_some_and(|a| {
                                a.len() <= 256
                                    && a.iter().all(|e| {
                                        e.as_str().is_some_and(|s| {
                                            s.len() == 2
                                                && s.bytes().all(|c| c.is_ascii_alphabetic())
                                        })
                                    })
                            }) => {}
                        _ => return Err(bad(format!("invalid setting {k}"))),
                    }
                    let setting = if k == "watchCountries" {
                        "watchlistCountries"
                    } else {
                        k
                    };
                    updated[setting] = v.clone();
                }
                if let Some(store) = &self.store {
                    store
                        .update_settings(&updated, self.now)
                        .map_err(internal)?;
                    if updated["retentionDays"] == 0 {
                        self.minutes.clear();
                    }
                }
                self.watch = watch_countries(&updated);
                self.alerts_dirty |= updated["recordHostnames"] != self.settings["recordHostnames"];
                self.settings = updated;
                self.last_prune = None;
                self.maintain_history(self.now);
            }
            "trust.add" | "trust.remove" => {
                let mut rules = self.trust.clone();
                if op == "trust.add" {
                    let mut rule: crate::rules::TrustRule =
                        serde_json::from_value(a.clone()).map_err(|_| bad("invalid trust rule"))?;
                    if !rule.valid() || rules.len() >= 10000 {
                        return Err(bad("invalid trust scope or capacity"));
                    }
                    rule.team_id = rule.app_id.and_then(|id| {
                        self.flows
                            .values()
                            .find(|f| f.row.app_id == id)
                            .and_then(|f| f.row.team_id.clone())
                    });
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
                    for (key, alert) in self.alerts.iter_mut().filter(|(_, v)| v["alertId"] == id) {
                        if let Some(changes) = &mut self.alert_changes {
                            changes.entry(key.clone()).or_insert(false);
                        }
                        alert["status"] = json!("trusted");
                    }
                }
            }
            "alerts.ack" | "alerts.mute" => {
                let ids = a["ids"].as_array().ok_or_else(|| bad("missing ids"))?;
                if ids.len() > 1000 || ids.iter().any(|v| !v.is_u64()) {
                    return Err(bad("invalid alert ids"));
                }
                for (key, alert) in self
                    .alerts
                    .iter_mut()
                    .filter(|(_, v)| ids.contains(&v["alertId"]))
                {
                    if let Some(changes) = &mut self.alert_changes {
                        changes.entry(key.clone()).or_insert(false);
                    }
                    if op == "alerts.mute" {
                        alert["muteUntilUs"] = if a["permanent"] == true {
                            Value::Null
                        } else {
                            json!(self.now.saturating_add(crate::DAY))
                        };
                    }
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
            "geo.update_failed" => {
                let (dir, fallback) = self
                    .geo_paths
                    .clone()
                    .ok_or_else(|| bad("no geographic database directory configured"))?;
                let edition = a["edition"]
                    .as_str()
                    .ok_or_else(|| bad("missing edition"))?;
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|_| bad("system clock unavailable"))?
                    .as_secs();
                ng_geo::record_update_failure(&dir, edition, now).map_err(bad)?;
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
                if self.alert_changes.is_some() {
                    fresh.enable_alert_events();
                }
                fresh.store = self.store.take();
                fresh.source = self.source.clone();
                fresh.status = self.status.clone();
                fresh.locals = std::mem::take(&mut self.locals);
                fresh.geo = std::mem::take(&mut self.geo);
                fresh.geo_paths = self.geo_paths.take();
                fresh.locale = self.locale.clone();
                fresh.home = self.home;
                fresh.home_country = self.home_country.take();
                fresh.interfaces = std::mem::take(&mut self.interfaces);
                fresh.iface_names = std::mem::take(&mut self.iface_names);
                std::mem::swap(self, &mut fresh);
            }
            _ => return Err(("unknown_op", op.into())),
        }
        self.advance(self.now);
        if op.starts_with("alerts.") || op.starts_with("trust.") {
            self.alerts_dirty=true;
            self.flush_state();
        }
        Ok(json!({}))
    }
}
