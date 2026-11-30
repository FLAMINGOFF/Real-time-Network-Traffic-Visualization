#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    let (edition, now, archive) = match data.split_at_checked(9) {
        Some((h, archive)) if h[0] <= 1 => (
            if h[0] == 0 {
                "GeoLite2-City"
            } else {
                "GeoLite2-ASN"
            },
            u64::from_le_bytes(h[1..].try_into().unwrap()),
            archive,
        ),
        _ => ("GeoLite2-City", 1_800_000_000, data),
    };
    let _ = ng_geo::validate_archive(archive, edition, now);
});
