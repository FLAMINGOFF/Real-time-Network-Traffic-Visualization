//! Offline lookup. Geographic results are absent when a database has no matching record.
#![forbid(unsafe_code)]
pub mod install;
pub use install::{install_maxmind_archive, record_update_failure, validate_archive};

use maxminddb::Reader;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddrClass {
    Loopback,
    Private,
    LinkLocal,
    Cgnat,
    Multicast,
    FakeIp,
    Reserved,
    Public,
}

pub fn normalized(ip: IpAddr) -> IpAddr {
    if let IpAddr::V6(v) = ip {
        if let Some(v4) = v.to_ipv4_mapped() {
            return v4.into();
        }
        let b = v.octets();
        if b[..12] == [0, 100, 255, 155, 0, 0, 0, 0, 0, 0, 0, 0] {
            return Ipv4Addr::new(b[12], b[13], b[14], b[15]).into();
        }
        if b[..6] == [0, 100, 255, 155, 0, 1] && b[8] == 0 {
            return Ipv4Addr::new(b[6], b[7], b[9], b[10]).into();
        }
        if b[..2] == [0x20, 0x02] {
            return Ipv4Addr::new(b[2], b[3], b[4], b[5]).into();
        }
    }
    ip
}

pub fn classify(ip: IpAddr) -> AddrClass {
    match normalized(ip) {
        IpAddr::V4(v) if v.is_loopback() => AddrClass::Loopback,
        IpAddr::V4(v) if v.is_private() => AddrClass::Private,
        IpAddr::V4(v) if v.is_link_local() => AddrClass::LinkLocal,
        IpAddr::V4(v) if v.is_multicast() || v.is_broadcast() => AddrClass::Multicast,
        IpAddr::V4(v) => match v.octets() {
            [100, 64..=127, ..] => AddrClass::Cgnat,
            [198, 18 | 19, ..] => AddrClass::FakeIp,
            [0 | 240..=255, ..] | [192, 0, 0 | 2, _] | [198, 51, 100, _] | [203, 0, 113, _] => {
                AddrClass::Reserved
            }
            _ => AddrClass::Public,
        },
        IpAddr::V6(v) if v.is_loopback() => AddrClass::Loopback,
        IpAddr::V6(v) if v.is_unique_local() => AddrClass::Private,
        IpAddr::V6(v) if v.is_unicast_link_local() => AddrClass::LinkLocal,
        IpAddr::V6(v) if v.is_multicast() => AddrClass::Multicast,
        IpAddr::V6(v)
            if v.is_unspecified()
                || v.segments()[..2] == [0x2001, 0xdb8]
                || v.segments()[..4] == [0x100, 0, 0, 0] =>
        {
            AddrClass::Reserved
        }
        _ => AddrClass::Public,
    }
}

#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct GeoInfo {
    pub country_level: bool,
    pub dbip: bool,
    pub is_anycast: bool,
    pub accuracy_km: Option<f64>,
    pub country: Option<String>,
    pub city: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub asn: Option<u32>,
    pub organization: Option<String>,
}

#[derive(Default)]
pub struct GeoDb {
    city: Option<Reader<Vec<u8>>>,
    asn: Option<Reader<Vec<u8>>>,
    fallback: Option<Reader<Vec<u8>>>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Country {
    iso_code: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct City {
    names: BTreeMap<String, String>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Location {
    accuracy_radius: Option<u16>,
    latitude: Option<f64>,
    longitude: Option<f64>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Entry {
    traits: Traits,
    country: Country,
    city: City,
    location: Location,
    autonomous_system_number: Option<u32>,
    autonomous_system_organization: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Traits {
    is_anycast: bool,
}

fn known_anycast(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => matches!(
            &ip.octets()[..3],
            [1, 1, 1]
                | [1, 0, 0]
                | [8, 8, 8]
                | [8, 8, 4]
                | [9, 9, 9]
                | [149, 112, 112]
                | [208, 67, 222]
        ),
        IpAddr::V6(ip) => matches!(
            &ip.segments()[..3],
            [0x2606, 0x4700, 0x4700] | [0x2001, 0x4860, 0x4860] | [0x2620, 0xfe, 0]
        ),
    }
}

fn open_if_exists(path: &Path, edition: &str) -> Result<Option<Reader<Vec<u8>>>, String> {
    let meta = match path.metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    if !meta.is_file() || meta.len() > 512 * 1024 * 1024 {
        return Err("invalid geographic database size".into());
    }
    let _interval = ng_launch::Interval::mmdb_open();
    let reader = Reader::open_readfile(path).map_err(|e| e.to_string())?;
    if !reader
        .metadata()
        .database_type
        .to_ascii_lowercase()
        .contains(edition)
    {
        return Err(format!("expected {edition} database"));
    }
    Ok(Some(reader))
}

#[derive(Deserialize)]
struct CountryPoint {
    lat: f64,
    lon: f64,
    en: String,
    zh: String,
}
fn country_points() -> &'static BTreeMap<String, CountryPoint> {
    static POINTS: std::sync::OnceLock<BTreeMap<String, CountryPoint>> = std::sync::OnceLock::new();
    POINTS.get_or_init(|| {
        serde_json::from_str(include_str!("../data/countries.json"))
            .expect("valid bundled Natural Earth points")
    })
}
pub fn country_codes() -> impl Iterator<Item = &'static str> {
    country_points().keys().map(String::as_str)
}
pub fn country_name(code: &str, locale: &str) -> Option<&'static str> {
    country_points().get(code).map(|p| {
        if locale.starts_with("zh") {
            p.zh.as_str()
        } else {
            p.en.as_str()
        }
    })
}
impl GeoDb {
    pub fn open(dir: &Path, fallback: Option<&Path>) -> Result<Self, String> {
        let city = open_if_exists(&dir.join("GeoLite2-City.mmdb"), "city")?;
        let asn = open_if_exists(&dir.join("GeoLite2-ASN.mmdb"), "asn")?;
        let fallback = match fallback {
            Some(path) => open_if_exists(path, "country")?,
            None => None,
        };
        Ok(Self {
            city,
            asn,
            fallback,
        })
    }
    pub fn status(&self) -> [bool; 3] {
        [
            self.city.is_some(),
            self.asn.is_some(),
            self.fallback.is_some(),
        ]
    }
    pub fn details(&self, directory: Option<&Path>) -> serde_json::Value {
        let state = directory.map(install::read_state).unwrap_or_default();
        let slots = [
            ("city", "GeoLite2-City", &self.city),
            ("asn", "GeoLite2-ASN", &self.asn),
            ("fallback", "DB-IP", &self.fallback),
        ];
        let mut v = serde_json::json!({});
        for (label, edition, reader) in slots {
            v[label] = serde_json::json!({"active":reader.is_some(),"type":reader.as_ref().map(|r|&r.metadata().database_type),"buildEpoch":reader.as_ref().map(|r|r.metadata().build_epoch),"source":state[edition]["source"].as_str().unwrap_or(if label=="fallback"{"dbip"}else{"local"}),"expired":state[edition]["expired"].as_bool().unwrap_or(false),"attribution":if label=="fallback"{"IP Geolocation by DB-IP"}else{"MaxMind"}});
        }
        v
    }
    pub fn lookup(&self, ip: IpAddr, lang: &str) -> GeoInfo {
        let ip = normalized(ip);
        if classify(ip) != AddrClass::Public {
            return GeoInfo::default();
        }
        let primary = self
            .city
            .as_ref()
            .and_then(|r| r.lookup(ip).ok()?.decode::<Entry>().ok().flatten())
            .unwrap_or_default();
        let fallback_needed = primary.country.iso_code.is_none();
        let country = primary.country.iso_code.or_else(|| {
            self.fallback
                .as_ref()?
                .lookup(ip)
                .ok()?
                .decode::<Entry>()
                .ok()??
                .country
                .iso_code
        });
        let org = self
            .asn
            .as_ref()
            .and_then(|r| r.lookup(ip).ok()?.decode::<Entry>().ok().flatten())
            .unwrap_or_default();
        let country_level = country.is_some()
            && (primary.location.latitude.is_none() || primary.location.longitude.is_none());
        let point = country.as_deref().and_then(|s| country_points().get(s));
        let (lat, lon) = if country_level {
            (point.map(|p| p.lat), point.map(|p| p.lon))
        } else {
            (primary.location.latitude, primary.location.longitude)
        };
        let dbip = country.is_some()
            && fallback_needed
            && self.fallback.as_ref().is_some_and(|r| {
                let name = r.metadata().database_type.to_ascii_lowercase();
                name.contains("dbip") || name.contains("db-ip")
            });
        GeoInfo {
            country_level,
            dbip,
            is_anycast: primary.traits.is_anycast || known_anycast(ip),
            accuracy_km: if country_level {
                Some(500.)
            } else {
                primary.location.accuracy_radius.map(f64::from)
            },
            country,
            city: primary
                .city
                .names
                .get(lang)
                .or_else(|| primary.city.names.get("en"))
                .cloned(),
            lat,
            lon,
            asn: org.autonomous_system_number,
            organization: org.autonomous_system_organization,
        }
    }
}

/// Validate a local MaxMind file before atomically replacing its edition's slot.
pub fn import_mmdb(source: &Path, directory: &Path) -> Result<(), String> {
    use std::io::Read;
    let original = std::fs::File::open(source).map_err(|e| e.to_string())?;
    let meta = original.metadata().map_err(|e| e.to_string())?;
    const LIMIT: u64 = 512 * 1024 * 1024;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err("invalid database file".into());
    }
    let mut bytes = Vec::new();
    original
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err("database is too large".into());
    }
    let reader = Reader::from_source(bytes.as_slice()).map_err(|e| e.to_string())?;
    let name = match reader.metadata().database_type.as_str() {
        "GeoLite2-City" | "GeoIP2-City" => "GeoLite2-City.mmdb",
        "GeoLite2-ASN" | "GeoIP2-ASN" => "GeoLite2-ASN.mmdb",
        _ => return Err("expected a City or ASN database".into()),
    };
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    install::write_file(directory, name, &bytes)?;
    let mut state = install::read_state(directory);
    let edition = name.trim_end_matches(".mmdb");
    state[edition] =
        serde_json::json!({"buildEpoch":reader.metadata().build_epoch,"source":"import"});
    install::write_state(directory, &state)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn special_ranges() {
        for (ip, class) in [
            ("::ffff:127.0.0.1", AddrClass::Loopback),
            ("64:ff9b::c000:0201", AddrClass::Reserved),
            ("2002:c0a8:0101::1", AddrClass::Private),
            ("100.64.0.1", AddrClass::Cgnat),
            ("198.19.255.1", AddrClass::FakeIp),
            ("2606:4700::1111", AddrClass::Public),
        ] {
            assert_eq!(classify(ip.parse().unwrap()), class);
        }
    }
}
