use super::{NgFrame, PlaceKey, ServiceKey};
use crate::layout::NgStrRef;
use ng_engine::{Engine, FlowRow};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

impl NgFrame {
    pub(crate) fn string_at(&self, reference: NgStrRef) -> &str {
        let start = reference.off as usize;
        let end = start + reference.len as usize;
        std::str::from_utf8(&self.strings[start..end]).unwrap_or_default()
    }

    pub(crate) fn inspect(&self, engine: &Engine, op: &str, id: u64) -> Option<Value> {
        match op {
            "arcs.get" => {
                let arc = self.arcs.iter().find(|arc| arc.id == id)?;
                let node = self.nodes.get(arc.node_index as usize)?;
                let mut rows: Vec<_> = engine
                    .render_rows()
                    .filter(|row| {
                        row.app_id == arc.app_id
                            && PlaceKey::from_row(row).is_some_and(|k| k.id() == node.id)
                    })
                    .collect();
                rows.sort_unstable_by(|a, b| {
                    (b.up_bps + b.down_bps)
                        .total_cmp(&(a.up_bps + a.down_bps))
                        .then(a.flow_id.cmp(&b.flow_id))
                });
                rows.truncate(50);
                Some(
                    json!({"arcId":id,"appId":arc.app_id,"nodeId":node.id,"nodeLabel":self.string_at(node.label),
                    "upBps":arc.up_bps,"downBps":arc.down_bps,"flows":rows}),
                )
            }
            "nodes.get" => {
                let node = self.nodes.iter().find(|node| node.id == id)?;
                let rows = engine
                    .render_rows()
                    .filter(|row| PlaceKey::from_row(row).is_some_and(|k| k.id() == id));
                let mut value = endpoints(rows);
                value["nodeId"] = id.into();
                value["label"] = self.string_at(node.label).into();
                value["lat"] = node.lat.into();
                value["lon"] = node.lon.into();
                value["kind"] = node.kind.into();
                value["precision"] = node.precision.into();
                Some(value)
            }
            "star.get" => {
                let entity = self.entities.iter().find(|entity| entity.id == id)?;
                let mut value = endpoints(
                    engine
                        .render_rows()
                        .filter(|row| ServiceKey::from_row(row).id() == id),
                );
                value["entityId"] = id.into();
                value["label"] = self.string_at(entity.label).into();
                value["kind"] = entity.kind.into();
                value["risk"] = entity.risk.into();
                Some(value)
            }
            _ => None,
        }
    }
}

fn endpoints<'a>(rows: impl Iterator<Item = &'a FlowRow>) -> Value {
    let mut apps = BTreeMap::new();
    let mut names = BTreeMap::new();
    let mut asns = BTreeSet::new();
    let mut rtts = Vec::new();
    let mut uncertain = false;
    for row in rows {
        apps.insert(row.app_id, row.app.as_str());
        if let Some(host) = &row.host {
            *names.entry(host.as_str()).or_insert(0.0) += row.up_bps + row.down_bps;
        }
        asns.extend(row.asn);
        rtts.extend(row.rtt_us);
        uncertain |= row.location_uncertain;
    }
    let mut names: Vec<_> = names.into_iter().collect();
    names.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    names.truncate(3);
    let median = if rtts.is_empty() {
        None
    } else {
        let middle = rtts.len() / 2;
        Some(*rtts.select_nth_unstable(middle).1)
    };
    json!({"apps":apps.into_iter().map(|(id,name)|json!({"appId":id,"name":name})).collect::<Vec<_>>(),
        "hosts":names.into_iter().map(|(host,_)|host).collect::<Vec<_>>(),"asns":asns,
        "medianRttUs":median,"locationUncertain":uncertain})
}
