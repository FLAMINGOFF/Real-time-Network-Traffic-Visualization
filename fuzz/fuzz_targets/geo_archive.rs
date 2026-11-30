#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    let _ = ng_geo::validate_archive(data, "GeoLite2-City", 1_800_000_000);
});
