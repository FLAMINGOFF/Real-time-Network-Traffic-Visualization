use crate::{Engine, Key};
use std::collections::HashMap;

impl Engine {
    pub(super) fn correlate_proxies(&mut self, now: u64) {
        self.proxy_pending
            .retain(|_, (_, _, _, created)| now.saturating_sub(*created) <= 5_000_000);
        if !self
            .proxy_pending
            .values()
            .any(|(key, _, _, _)| self.proxy_listeners.contains_key(&key.remote.port()))
        {
            return;
        }
        let known: Vec<_> = self
            .proxy_pending
            .values()
            .filter_map(|(key, _, _, _)| {
                let flow = self.flows.get(key)?;
                if flow.row.proxy_app_id.is_some() {
                    return None;
                }
                let pid = *self.proxy_listeners.get(&key.remote.port())?;
                let name = ng_identity::resolve(pid, &self.procs, "");
                self.procs.contains_key(&pid).then_some((*key, name))
            })
            .take(128)
            .collect();
        for (key, name) in known {
            let id = self.app_id(&name.key);
            let label = name.name;
            if let Some(f) = self.flows.get_mut(&key) {
                f.row.proxy_app_id = Some(id);
                f.row.proxy_app = Some(label);
            }
        }
        let listeners: std::collections::HashSet<_> =
            self.proxy_listeners.values().copied().collect();
        let mut endpoints: HashMap<(i32, u16), Vec<Key>> = HashMap::new();
        for key in self.by_id.values().rev() {
            let f = &self.flows[key].row;
            if key.proto == 6
                && !key.remote.ip().is_loopback()
                && listeners.contains(&f.pid)
                && f.linked_flow_id.is_none()
                && now.saturating_sub(f.first_seen_us) <= 5_500_000
            {
                endpoints
                    .entry((f.pid, f.remote_port))
                    .or_default()
                    .push(*key);
            }
        }
        self.proxy_pending
            .retain(|&inner_id, (inner_key, host, port, created)| {
                let Some(inner) = self.flows.get(inner_key) else {
                    return false;
                };
                let Some(pid) = self.proxy_listeners.get(&inner_key.remote.port()) else {
                    return true;
                };
                let Some(possible) = endpoints.get(&(*pid, *port)) else {
                    return true;
                };
                let mut candidates = possible
                    .iter()
                    .filter_map(|k| {
                        let outer = &self.flows[k].row;
                        let in_window = outer.first_seen_us >= created.saturating_sub(500_000)
                            && outer.first_seen_us <= created.saturating_add(5_000_000);
                        let named = outer.host.as_deref() == Some(host)
                            || host.parse::<std::net::IpAddr>().ok() == Some(outer.remote_ip)
                            || self
                                .names
                                .get(&outer.remote_ip)
                                .is_some_and(|(name, expiry)| name == host && *expiry >= now);
                        (in_window && named && outer.linked_flow_id.is_none()).then_some((
                            outer.first_seen_us,
                            outer.flow_id,
                            *k,
                        ))
                    })
                    .collect::<Vec<_>>();
                candidates.sort_by_key(|(ts, id, _)| (*ts, *id));
                let Some(&(_, outer_id, key)) = candidates.first() else {
                    return true;
                };
                let inherited = (
                    inner.row.app.clone(),
                    inner.row.group_key.clone(),
                    inner.row.app_id,
                    inner.row.signing,
                    inner.row.category.clone(),
                    inner.row.team_id.clone(),
                    inner.signing,
                    inner.exec_path.clone(),
                    inner.background,
                    inner.apple,
                    inner.monitor_process,
                );
                let outer = self.flows.get_mut(&key).expect("indexed outer flow");
                outer.row.proxy_app = Some(outer.row.app.clone());
                outer.row.proxy_app_id = Some(outer.row.app_id);
                let proxy_id = outer.row.proxy_app_id;
                let proxy_name = outer.row.proxy_app.clone();
                outer.row.linked_flow_id = Some(inner_id);
                outer.row.path = "proxy".into();
                outer.row.app = inherited.0;
                outer.row.group_key = inherited.1;
                outer.row.app_id = inherited.2;
                outer.row.signing = inherited.3;
                outer.row.category = inherited.4;
                outer.row.team_id = inherited.5;
                outer.signing = inherited.6;
                outer.exec_path = inherited.7;
                outer.background = inherited.8;
                outer.apple = inherited.9;
                outer.monitor_process = inherited.10;
                outer.row.confidence = if candidates.len() == 1 { 60 } else { 50 };
                let inner = self.flows.get_mut(inner_key).expect("indexed proxy flow");
                inner.row.linked_flow_id = Some(outer_id);
                inner.row.proxy_leg = true;
                inner.row.proxy_app_id = proxy_id;
                inner.row.proxy_app = proxy_name;
                false
            });
    }
}
