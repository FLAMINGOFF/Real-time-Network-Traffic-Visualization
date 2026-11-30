use ng_geo::GeoDb;
use std::fs;
use std::path::Path;

#[test]
fn official_public_databases_resolve_city_asn_and_offline_country() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/geo");
    let root = std::env::temp_dir().join(format!("netglobe-geo-sample-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let fallback = fixtures.join("GeoIP2-Country-Test.mmdb");
    let country_only = GeoDb::open(&root, Some(&fallback)).unwrap();
    let japan = "2001:218::1".parse().unwrap();
    assert_eq!(
        country_only.lookup(japan, "en").country.as_deref(),
        Some("JP")
    );
    let fallback_record = country_only.lookup(japan, "zh-CN");
    assert!(fallback_record.country_level);
    assert!(fallback_record.lat.is_some() && fallback_record.lon.is_some());
    assert!(fallback_record.city.is_none());
    assert_eq!(ng_geo::country_name("JP", "zh-CN"), Some("日本"));
    fs::copy(
        fixtures.join("GeoIP2-City-Test.mmdb"),
        root.join("GeoLite2-City.mmdb"),
    )
    .unwrap();
    fs::copy(
        fixtures.join("GeoLite2-ASN-Test.mmdb"),
        root.join("GeoLite2-ASN.mmdb"),
    )
    .unwrap();
    let db = GeoDb::open(&root, Some(&fallback)).unwrap();
    let point = db.lookup(japan, "en");
    assert_eq!(point.country.as_deref(), Some("JP"));
    assert!((point.lat.unwrap() - 35.68536).abs() < 0.01);
    assert!((point.lon.unwrap() - 139.75309).abs() < 0.01);
    assert_eq!(db.lookup("1.0.0.1".parse().unwrap(), "en").asn, Some(15169));
    assert!(
        db.lookup("127.0.0.1".parse().unwrap(), "en")
            .country
            .is_none()
    );
    fs::remove_dir_all(root).unwrap();
}
