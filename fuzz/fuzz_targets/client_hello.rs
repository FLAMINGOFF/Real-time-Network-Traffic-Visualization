#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    if data.len() > ng_parse::MAX_HANDSHAKE - 4 {
        return;
    }
    let n = data.len();
    let mut record = vec![
        22,
        3,
        3,
        ((n + 4) >> 8) as u8,
        (n + 4) as u8,
        1,
        (n >> 16) as u8,
        (n >> 8) as u8,
        n as u8,
    ];
    record.extend_from_slice(data);
    let _ = ng_parse::client_hello(&record);
});
