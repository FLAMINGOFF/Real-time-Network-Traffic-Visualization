use ng_engine::{AddrClass, FlowRow, classify};
use std::hash::Hasher;
use std::net::IpAddr;
use xxhash_rust::xxh64::Xxh64;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) enum PlaceKey<'a> {
    City(&'a str, &'a str),
    Country(&'a str),
    Grid(i16, i16),
    Lan,
    LocalProxy {
        app: Option<u32>,
        port: u16,
        label: Option<&'a str>,
    },
    Unknown,
}
impl<'a> PlaceKey<'a> {
    pub(super) fn from_row(row: &'a FlowRow) -> Option<Self> {
        let class = classify(row.remote_ip);
        if class == AddrClass::Loopback {
            return (row.path == "proxy" || row.proxy_app_id.is_some()).then_some(
                Self::LocalProxy {
                    app: row.proxy_app_id,
                    port: row.remote_port,
                    label: row.proxy_app.as_deref(),
                },
            );
        }
        if matches!(
            class,
            AddrClass::Private | AddrClass::LinkLocal | AddrClass::Multicast | AddrClass::Cgnat
        ) {
            return Some(Self::Lan);
        }
        let coords = row
            .lat
            .zip(row.lon)
            .filter(|(a, b)| (-90.0..=90.0).contains(a) && (-180.0..=180.0).contains(b));
        let Some((lat, lon)) = coords else {
            return Some(Self::Unknown);
        };
        let country = row.country.as_deref().unwrap_or("");
        if row.country_level && !country.is_empty() {
            return Some(Self::Country(country));
        }
        Some(match row.city.as_deref() {
            Some(city) if !city.is_empty() => Self::City(country, city),
            _ if !country.is_empty() => Self::Country(country),
            _ => Self::Grid((lat * 10.0).round() as i16, (lon * 10.0).round() as i16),
        })
    }
    pub(super) fn kind(self) -> u8 {
        match self {
            Self::City(..) => 0,
            Self::Country(_) => 1,
            Self::Grid(..) => 2,
            Self::Lan => 3,
            Self::LocalProxy { .. } => 4,
            Self::Unknown => 5,
        }
    }
    pub(super) fn label(self) -> String {
        match self {
            Self::City("", c) => c.to_owned(),
            Self::City(iso, c) => format!("{c}, {iso}"),
            Self::Country(iso) => iso.to_owned(),
            Self::Grid(x, y) => format!("{:.1}°, {:.1}°", f32::from(x) / 10., f32::from(y) / 10.),
            Self::Lan => "LAN".into(),
            Self::LocalProxy {
                label: Some(name), ..
            } => name.to_owned(),
            Self::LocalProxy { port, .. } => format!("Local proxy · {port}"),
            Self::Unknown => "Unknown".into(),
        }
    }
    pub(super) fn id(self) -> u64 {
        let mut h = Xxh64::new(0);
        h.write(&[self.kind()]);
        match self {
            Self::City(iso, c) => {
                h.write(iso.as_bytes());
                h.write(&[0]);
                h.write(c.as_bytes());
            }
            Self::Country(iso) => h.write(iso.as_bytes()),
            Self::LocalProxy { app: Some(id), .. } => {
                h.write(&[1]);
                h.write(&id.to_le_bytes());
            }
            Self::LocalProxy { port, .. } => {
                h.write(&[0]);
                h.write(&port.to_le_bytes());
            }
            Self::Grid(x, y) => {
                h.write(&x.to_le_bytes());
                h.write(&y.to_le_bytes());
            }
            _ => {}
        }
        h.finish()
    }
    pub(super) fn coords(self, r: &FlowRow, home: [f32; 2]) -> [f32; 2] {
        match self {
            Self::Unknown | Self::Lan | Self::LocalProxy { .. } => home,
            Self::Grid(x, y) => [f32::from(x) / 10., f32::from(y) / 10.],
            _ => [
                r.lat.unwrap_or_default() as f32,
                r.lon.unwrap_or_default() as f32,
            ],
        }
    }
}
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) enum ServiceKey<'a> {
    Domain(&'a str),
    Asn(u32),
    V4([u8; 3]),
    V6([u16; 3]),
    Unknown,
}
impl<'a> ServiceKey<'a> {
    pub(super) fn from_row(r: &'a FlowRow) -> Self {
        if let Some(domain) = r.registrable.as_deref().filter(|v| !v.is_empty()) {
            return Self::Domain(domain);
        }
        if let Some(asn) = r.asn {
            return Self::Asn(asn);
        }
        if r.remote_ip.is_unspecified() {
            return Self::Unknown;
        }
        match r.remote_ip {
            IpAddr::V4(v) => {
                let [a, b, c, _] = v.octets();
                Self::V4([a, b, c])
            }
            IpAddr::V6(v) => {
                let [a, b, c, ..] = v.segments();
                Self::V6([a, b, c])
            }
        }
    }
    pub(super) fn kind(self) -> u8 {
        match self {
            Self::Domain(_) => 0,
            Self::Asn(_) => 1,
            Self::V4(_) | Self::V6(_) => 2,
            Self::Unknown => 3,
        }
    }
    pub(super) fn label(self) -> String {
        match self {
            Self::Domain(d) => d.to_owned(),
            Self::Asn(n) => format!("AS{n}"),
            Self::V4([a, b, c]) => format!("{a}.{b}.{c}.0/24"),
            Self::V6([a, b, c]) => format!("{a:x}:{b:x}:{c:x}::/48"),
            Self::Unknown => "Unknown".into(),
        }
    }
    pub(super) fn id(self) -> u64 {
        let mut h = Xxh64::new(0);
        h.write(&[self.kind()]);
        match self {
            Self::Domain(d) => h.write(d.as_bytes()),
            Self::Asn(n) => h.write(&n.to_le_bytes()),
            Self::V4(bytes) => h.write(&bytes),
            Self::V6(parts) => {
                for p in parts {
                    h.write(&p.to_be_bytes());
                }
            }
            Self::Unknown => {}
        }
        h.finish()
    }
}
pub(super) fn matches(r: &FlowRow, term: &str) -> bool {
    if term.is_empty() {
        return false;
    }
    [
        Some(r.app.as_str()),
        r.host.as_deref(),
        r.registrable.as_deref(),
        r.city.as_deref(),
        r.country.as_deref(),
    ]
    .into_iter()
    .flatten()
    .any(|s| s.to_lowercase().contains(term))
        || r.remote_ip.to_string().contains(term)
        || r.asn.is_some_and(|id| term == format!("as{id}"))
}
