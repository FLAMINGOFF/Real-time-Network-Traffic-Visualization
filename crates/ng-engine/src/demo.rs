use crate::{Engine, Packet};
use ng_geo::GeoInfo;
use ng_identity::Process;
use ng_proto::{Dir, PacketRecord, TcpMeta};
use std::net::{IpAddr, Ipv4Addr};

const DESTS: [(&str, &str, &str, f64, f64); 6] = [
    ("library.example", "US", "New York", 40.7128, -74.006),
    ("media.example", "JP", "Tokyo", 35.6762, 139.6503),
    ("sync.example", "DE", "Frankfurt", 50.1109, 8.6821),
    ("objects.example", "AU", "Sydney", -33.8688, 151.2093),
    ("files.example", "BR", "São Paulo", -23.5505, -46.6333),
    (
        "metrics.google-analytics.com",
        "GB",
        "London",
        51.5074,
        -0.1278,
    ),
];
const APPS: [&str; 4] = ["Demo Browser", "Demo Music", "Demo Sync", "Demo Analytics"];

impl Engine {
    pub fn demo_tick_profile(&mut self, now_us: u64, scenario: &str) {
        if scenario == "stress-5k" {
            self.stress_tick(now_us);
            return;
        }
        self.demo_tick(now_us);
        if scenario == "alerts" {
            if let Some(f) = self
                .flows
                .values_mut()
                .find(|f| f.row.host.as_deref() == Some(DESTS[5].0))
            {
                let delta = 20_000_000_u64.saturating_sub(f.row.bytes_up);
                f.row.bytes_up += delta;
                self.total_up += delta;
                f.background = true;
                f.tls_seen = true;
                f.row.initiated_locally = Some(true);
            }
            self.advance(now_us);
        }
    }

    fn stress_tick(&mut self, now: u64) {
        const FLOWS: usize = 100_000;
        const NODES: usize = 2_000;
        const APPS: usize = 1_000;
        const PATHS: usize = 5_000;
        let now = now.max(self.now);
        if self.stress_keys.len() != FLOWS {
            self.flows.clear();
            self.rows_in_id_order = true;
            self.by_id.clear();
            self.apps.clear();
            self.procs.clear();
            self.alerts.clear();
            self.activity.clear();
            self.windows = 0;
            self.start = now;
            self.total_up = 0;
            self.total_down = 0;
            self.stress_keys = Vec::with_capacity(FLOWS);
            self.demo_seq = 0;
            for i in 0..FLOWS {
                let path = i % PATHS;
                let app = path % APPS;
                let edge = path / APPS;
                let node = (app + [0, 1000, 251, 751, 1501][edge]) % NODES;
                let remote = Ipv4Addr::new(198, 18, (node / 256) as u8, (node % 256) as u8);
                let key = crate::Key {
                    proto: 6,
                    local: (
                        Ipv4Addr::new(192, 0, 2, 1),
                        50000 + (i / PATHS * 5 + edge) as u16,
                    )
                        .into(),
                    remote: (remote, 443).into(),
                };
                let lat = (1. - 2. * (node as f64 + 0.5) / NODES as f64)
                    .asin()
                    .to_degrees();
                let lon = (node as f64 * 137.507764) % 360. - 180.;
                let geo = GeoInfo {
                    lat: Some(lat),
                    lon: Some(lon),
                    country: Some(DESTS[node % 6].1.into()),
                    city: Some(format!("Demo city {node}")),
                    ..Default::default()
                };
                let id = i as u64 + 1;
                let mut f = crate::model::Flow::new(id, key, now, geo);
                let row = &mut f.row;
                row.app_id = app as u32 + 1;
                row.group_key = format!("synthetic:stress-{app}");
                row.app = format!("Demo app {:04}", app + 1);
                self.apps.entry(row.group_key.clone()).or_insert(row.app_id);
                row.host = Some(format!("service-{node}.example"));
                row.name_source = "synthetic".into();
                row.confidence = 95;
                row.initiated_locally = Some(true);
                row.bytes_up = 500 + i as u64 % 4096;
                row.bytes_down = row.bytes_up * 3;
                row.up_bps = 32. + (path % 128) as f64;
                row.down_bps = row.up_bps * 3.;
                row.pkts_up = 1;
                row.pkts_down = 2;
                f.parse_done = true;
                self.total_up += row.bytes_up;
                self.total_down += row.bytes_down;
                self.flows.insert(key, f);
                self.by_id.insert(id, key);
                self.stress_keys.push(key);
            }
            self.packets = FLOWS as u64 * 3;
            self.next_id = FLOWS as u64 + 1;
        } else {
            // Rotate through one member from each arc; the remaining nineteen keep their last sample.
            let base = self.demo_seq as usize % 20 * PATHS;
            for (index, key) in self.stress_keys[base..base + PATHS].iter().enumerate() {
                let f = self.flows.get_mut(key).unwrap();
                let up = 32 + (index as u64 + self.demo_seq) % 128;
                f.row.bytes_up += up;
                f.row.bytes_down += 3 * up;
                f.row.pkts_up += 1;
                f.row.pkts_down += 1;
                f.row.last_seen_us = now;
                f.row.up_bps = up as f64;
                f.row.down_bps = 3. * up as f64;
                self.total_up += up;
                self.total_down += 3 * up;
            }
            self.packets += 2 * PATHS as u64;
        }
        self.demo_seq += 1;
        self.now = now;
        self.last_tick = now;
    }
    pub fn demo() -> Self {
        let mut e = Self::new();
        e.set_source("synthetic", "running");
        e.set_local_addresses([IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1))]);
        for (i, name) in APPS.iter().enumerate() {
            let pid = 100 + i as i32;
            e.procs.insert(
                pid,
                Process {
                    pid,
                    comm: name.to_string(),
                    path: Some(format!("/Applications/{name}.app/Contents/MacOS/{name}")),
                    bundle_id: Some(format!("example.demo.{i}")),
                    background: i == 3,
                    ..Default::default()
                },
            );
        }
        e.demo_tick(1_000_000);
        e
    }
    pub fn demo_tick(&mut self, now_us: u64) {
        let now = now_us.max(self.now);
        self.demo_seq = self.demo_seq.wrapping_add(1);
        for (i, (host, country, city, lat, lon)) in DESTS.iter().enumerate() {
            let remote = IpAddr::V4(Ipv4Addr::new(203, 0, 113, (i + 1) as u8));
            let local = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
            let app = if i == 5 { 3 } else { i % 3 };
            let port = 50000 + i as u16;
            let key = crate::Key {
                proto: 6,
                local: (local, port).into(),
                remote: (remote, 80).into(),
            };
            let fresh = !self.flows.contains_key(&key);
            let count = 400 + ((self.demo_seq.wrapping_mul(i as u64 + 3) * 17) % 1100) as u32;
            for out in [true, false] {
                let (src, dst, sport, dport, dir) = if out {
                    (local, remote, port, 80, Dir::Out)
                } else {
                    (remote, local, 80, port, Dir::In)
                };
                let bytes = if out && fresh {
                    Some(
                        format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n")
                            .into_bytes()
                            .into(),
                    )
                } else {
                    None
                };
                let size = if out { count } else { count * (i as u32 + 1) };
                self.ingest(Packet {
                    new_interface: None,
                    ts_us: now,
                    comm: APPS[app].into(),
                    record: PacketRecord {
                        ts_off_us: 0,
                        iface: 1,
                        dir,
                        proto: 6,
                        src,
                        dst,
                        sport,
                        dport,
                        ip_len: size,
                        l4_len: size.saturating_sub(40),
                        tcp: Some(TcpMeta {
                            seq: 1,
                            ack: 1,
                            flags: 16,
                            window: 65535,
                        }),
                        pid: 100 + app as i32,
                        epid: 0,
                        flags: 0,
                        payload: bytes,
                    },
                });
            }
            if let Some(f) = self.flows.get_mut(&key)
                && fresh
            {
                let geo = GeoInfo {
                    country: Some(country.to_string()),
                    city: Some(city.to_string()),
                    lat: Some(*lat),
                    lon: Some(*lon),
                    ..Default::default()
                };
                f.row.country = geo.country;
                f.row.city = geo.city;
                f.row.lat = geo.lat;
                f.row.lon = geo.lon;
                f.row.initiated_locally = Some(true);
            }
        }
        self.advance(now);
    }
}
