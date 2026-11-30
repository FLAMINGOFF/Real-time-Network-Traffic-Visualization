use crate::layout::*;
use ng_engine::FlowRow;
use std::collections::{BTreeMap, HashMap};
use std::f32::consts::TAU;
use xxhash_rust::xxh64::xxh64;

pub struct NgFrame {
    pub header: NgFrameHeader,
    arcs: Vec<NgArc>,
    nodes: Vec<NgNode>,
    apps: Vec<NgAppSlot>,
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
}

impl Traffic {
    fn add(&mut self, other: Self) {
        self.up += other.up;
        self.down += other.down;
        self.count += other.count;
        self.risk = self.risk.max(other.risk);
    }

    fn priority(&self, other: &Self) -> std::cmp::Ordering {
        self.risk
            .cmp(&other.risk)
            .then_with(|| (self.up + self.down).total_cmp(&(other.up + other.down)))
    }
}

#[derive(Default)]
struct Strings {
    data: Vec<u8>,
    refs: HashMap<String, NgStrRef>,
}

impl Strings {
    fn intern(&mut self, value: &str) -> NgStrRef {
        let mut short = value;
        let clipped;
        if value.len() > 120 {
            clipped = format!("{}…", &value[..value.floor_char_boundary(117)]);
            short = &clipped;
        }
        if let Some(existing) = self.refs.get(short) {
            return *existing;
        }
        if self.data.len() + short.len() > 1 << 20 {
            return NgStrRef::default();
        }
        let key = NgStrRef {
            off: self.data.len() as u32,
            len: short.len() as u32,
        };
        self.data.extend_from_slice(short.as_bytes());
        self.refs.insert(short.to_owned(), key);
        key
    }
}

struct Place {
    name: String,
    lat: f32,
    lon: f32,
    kind: u8,
    traffic: Traffic,
}

fn rank(value: &str) -> u8 {
    match value {
        "low" => 1,
        "medium" => 2,
        "high" => 3,
        _ => 0,
    }
}

fn orbit(id: u64, radius: f32) -> [f32; 3] {
    let angle = (id as f64 / u64::MAX as f64) as f32 * TAU;
    [radius * angle.cos(), radius * angle.sin(), 0.0]
}

impl NgFrame {
    pub(crate) fn build<'a>(
        rows: impl Iterator<Item = &'a FlowRow>,
        mut header: NgFrameHeader,
    ) -> Self {
        let mut places = BTreeMap::new();
        let mut applications = BTreeMap::new();
        let mut arcs = BTreeMap::new();
        let mut services = BTreeMap::new();
        let mut edges = BTreeMap::new();
        for row in rows {
            let app_id = row.app_id;
            let app_name = row.app.as_str();
            let country = row.country.as_deref().unwrap_or("");
            let city = row.city.as_deref().unwrap_or("");
            let (label, lat, lon, kind) = match (row.lat, row.lon) {
                (Some(lat), Some(lon))
                    if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) =>
                {
                    (
                        if city.is_empty() {
                            country.to_owned()
                        } else {
                            format!("{city}, {country}")
                        },
                        lat as f32,
                        lon as f32,
                        if city.is_empty() { 1 } else { 0 },
                    )
                }
                _ => ("Unknown".into(), header.home_lat, header.home_lon, 5),
            };
            let node_id = xxh64(format!("{kind}|{label}|{lat:.3}|{lon:.3}").as_bytes(), 0);
            let t = Traffic {
                up: row.up_bps as f32,
                down: row.down_bps as f32,
                count: 1,
                risk: rank(&row.risk),
            };
            header.total_up_bps += t.up;
            header.total_down_bps += t.down;
            header.flows_active += 1;
            header.max_risk = header.max_risk.max(t.risk);
            places
                .entry(node_id)
                .or_insert_with(|| Place {
                    name: label,
                    lat,
                    lon,
                    kind,
                    traffic: Traffic::default(),
                })
                .traffic
                .add(t);
            applications
                .entry(app_id)
                .or_insert_with(|| (app_name.to_owned(), Traffic::default()))
                .1
                .add(t);
            arcs.entry((app_id, node_id))
                .or_insert_with(Traffic::default)
                .add(t);
            let fallback;
            let service = if let Some(name) = row.registrable.as_deref() {
                name
            } else {
                fallback = match (row.asn, row.remote_ip) {
                    (Some(asn), _) => format!("AS{asn}"),
                    (None, std::net::IpAddr::V4(ip)) => format!(
                        "{}.{}.{}.0/24",
                        ip.octets()[0],
                        ip.octets()[1],
                        ip.octets()[2]
                    ),
                    (None, std::net::IpAddr::V6(ip)) => format!(
                        "{:x}:{:x}:{:x}::/48",
                        ip.segments()[0],
                        ip.segments()[1],
                        ip.segments()[2]
                    ),
                };
                &fallback
            };
            let entity_id = xxh64(service.as_bytes(), 0);
            services
                .entry(entity_id)
                .or_insert_with(|| (service.to_owned(), lat, lon, Traffic::default()))
                .3
                .add(t);
            edges
                .entry((app_id, entity_id))
                .or_insert_with(Traffic::default)
                .add(t);
        }
        let mut strings = Strings::default();
        let mut app_list: Vec<_> = applications.into_iter().collect();
        app_list.sort_by(|a, b| {
            (b.1.1.up + b.1.1.down)
                .total_cmp(&(a.1.1.up + a.1.1.down))
                .then(a.0.cmp(&b.0))
        });
        let mut app_indices = HashMap::new();
        let mut apps: Vec<_> = app_list
            .into_iter()
            .take(1000)
            .enumerate()
            .map(|(index, (id, (name, t)))| {
                app_indices.insert(id, index as u16);
                let display_name = strings.intern(&name);
                NgAppSlot {
                    app_id: id,
                    color_index: (id % 24) as u16,
                    risk: t.risk,
                    flags: if header.source_kind == 2 { 8 } else { 0 },
                    color_override: 0,
                    up_bps: t.up,
                    down_bps: t.down,
                    flows_active: t.count,
                    arc_count: 0,
                    category: 0,
                    signing: 0,
                    ui_presence: 0,
                    privacy: 0,
                    star_pos: orbit(xxh64(&id.to_le_bytes(), 0), 1.0),
                    display_name,
                    group_key: display_name,
                    icon_path: NgStrRef::default(),
                    spark: [0.0; 60],
                }
            })
            .collect();
        let mut candidates: Vec<_> = arcs.into_iter().collect();
        candidates.sort_by(|a, b| b.1.priority(&a.1).then(a.0.cmp(&b.0)));
        let mut retained = Vec::new();
        let mut needed = std::collections::BTreeSet::new();
        for ((app, node), t) in candidates {
            let Some(&slot) = app_indices.get(&app) else {
                header.hidden_arc_count += 1;
                continue;
            };
            if retained.len() >= 5000 || (needed.len() >= 2000 && !needed.contains(&node)) {
                header.hidden_arc_count += 1;
                continue;
            }
            needed.insert(node);
            retained.push((app, slot, node, t));
        }
        header.hidden_node_count = (places.len() - needed.len()) as u32;
        let mut nodes: Vec<_> = places
            .into_iter()
            .filter(|(id, _)| needed.contains(id))
            .collect();
        nodes.sort_by(|a, b| a.1.traffic.priority(&b.1.traffic).then(a.0.cmp(&b.0)));
        let mut node_indices = HashMap::new();
        let nodes: Vec<_> = nodes
            .into_iter()
            .enumerate()
            .map(|(i, (id, p))| {
                node_indices.insert(id, i as u32);
                NgNode {
                    id,
                    lat: p.lat,
                    lon: p.lon,
                    up_bps: p.traffic.up,
                    down_bps: p.traffic.down,
                    flows_active: p.traffic.count,
                    kind: p.kind,
                    risk: p.traffic.risk,
                    flags: 0,
                    precision: p.kind,
                    label: strings.intern(&p.name),
                }
            })
            .collect();
        retained.reverse();
        let arcs = retained
            .into_iter()
            .map(|(app, slot, node, t)| {
                apps[slot as usize].arc_count += 1;
                let mut key = [0; 12];
                key[..4].copy_from_slice(&app.to_le_bytes());
                key[4..].copy_from_slice(&node.to_le_bytes());
                let node_index = node_indices[&node];
                NgArc {
                    id: xxh64(&key, 0),
                    app_id: app,
                    app_slot: slot,
                    risk: t.risk,
                    flags: if nodes[node_index as usize].kind == 5 {
                        4
                    } else {
                        0
                    },
                    node_index,
                    flows_active: t.count,
                    up_bps: t.up,
                    down_bps: t.down,
                    age_s: 0.0,
                    _reserved: 0,
                }
            })
            .collect();
        let mut services: Vec<_> = services.into_iter().collect();
        services.sort_by(|a, b| b.1.3.priority(&a.1.3).then(a.0.cmp(&b.0)));
        let mut service_indices = HashMap::new();
        let entities = services
            .into_iter()
            .take(600)
            .enumerate()
            .map(|(i, (id, (name, lat, lon, t)))| {
                service_indices.insert(id, i as u32);
                NgStarEntity {
                    id,
                    pos: orbit(id, 0.55),
                    anchor_lat: lat,
                    anchor_lon: lon,
                    up_bps: t.up,
                    down_bps: t.down,
                    kind: 0,
                    risk: t.risk,
                    flags: 0,
                    _reserved: 0,
                    label: strings.intern(&name),
                }
            })
            .collect();
        let mut edges: Vec<_> = edges.into_iter().collect();
        edges.sort_by(|a, b| b.1.priority(&a.1).then(a.0.cmp(&b.0)));
        let edges = edges
            .into_iter()
            .filter_map(|((app, id), t)| {
                Some(NgStarEdge {
                    app_slot: u32::from(*app_indices.get(&app)?),
                    entity_index: *service_indices.get(&id)?,
                    up_bps: t.up,
                    down_bps: t.down,
                    risk: t.risk,
                    flags: 0,
                    _reserved: 0,
                })
            })
            .take(3000)
            .collect();
        Self {
            header,
            arcs,
            nodes,
            apps,
            entities,
            edges,
            strings: strings.data,
        }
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
