use flate2::{Compression, write::GzEncoder};
use ng_geo::{install_maxmind_archive, validate_archive};
use std::io::Cursor;
const ASN: &[u8] = include_bytes!("../../../fixtures/geo/GeoLite2-ASN-Test.mmdb");
fn archive(db: &[u8], mode: &str) -> Vec<u8> {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let mut add = |name: &str, data: &[u8], kind: tar::EntryType| {
        let mut h = tar::Header::new_gnu();
        h.set_mode(0o644);
        h.set_size(data.len() as u64);
        h.set_entry_type(kind);
        h.set_cksum();
        tar.append_data(
            &mut h,
            format!("GeoLite2-ASN_20260101/{name}"),
            Cursor::new(data),
        )
        .unwrap();
    };
    add("GeoLite2-ASN.mmdb", db, tar::EntryType::Regular);
    if mode == "duplicate" {
        add("GeoLite2-ASN.mmdb", db, tar::EntryType::Regular);
    }
    if mode != "no-license" {
        add("LICENSE.txt", b"Test license", tar::EntryType::Regular);
    }
    add(
        "COPYRIGHT.txt",
        b"Synthetic archive of MaxMind test data.",
        tar::EntryType::Regular,
    );
    if mode == "symlink" {
        add("other", b"", tar::EntryType::Symlink);
    }
    tar.into_inner().unwrap().finish().unwrap()
}
#[test]
fn valid_archive_installs_database_and_attribution_with_expiry_guard() {
    let reader = maxminddb::Reader::from_source(ASN).unwrap();
    let epoch = reader.metadata().build_epoch;
    let data = archive(ASN, "ok");
    assert_eq!(
        validate_archive(&data[..], "GeoLite2-ASN", epoch).unwrap(),
        ASN
    );
    for mode in ["duplicate", "no-license", "symlink"] {
        assert!(
            validate_archive(&archive(ASN, mode)[..], "GeoLite2-ASN", epoch).is_err(),
            "{mode}"
        );
    }
    assert!(validate_archive(&data[..], "GeoLite2-City", epoch).is_err());
    assert!(validate_archive(&data[..], "GeoLite2-ASN", epoch + 31 * 86400).is_err());
    let dir = std::env::temp_dir().join(format!("netglobe-archive-test-{}", std::process::id()));
    install_maxmind_archive(&data[..], "GeoLite2-ASN", &dir, epoch).unwrap();
    assert_eq!(std::fs::read(dir.join("GeoLite2-ASN.mmdb")).unwrap(), ASN);
    assert_eq!(
        std::fs::read(dir.join("GeoLite2-ASN-LICENSE.txt")).unwrap(),
        b"Test license"
    );
    assert!(
        install_maxmind_archive(
            &archive(b"not a database", "ok")[..],
            "GeoLite2-ASN",
            &dir,
            epoch
        )
        .is_err()
    );
    assert_eq!(std::fs::read(dir.join("GeoLite2-ASN.mmdb")).unwrap(), ASN);
    ng_geo::record_update_failure(&dir, "GeoLite2-ASN", epoch + 29 * 86400).unwrap();
    assert!(dir.join("GeoLite2-ASN.mmdb").exists());
    ng_geo::record_update_failure(&dir, "GeoLite2-ASN", epoch + 31 * 86400).unwrap();
    assert!(!dir.join("GeoLite2-ASN.mmdb").exists());
    let state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("state.json")).unwrap()).unwrap();
    assert_eq!(state["GeoLite2-ASN"]["expired"], true);
    for name in [
        "GeoLite2-ASN-LICENSE.txt",
        "GeoLite2-ASN-COPYRIGHT.txt",
        "state.json",
    ] {
        std::fs::remove_file(dir.join(name)).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}
