#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    let mut window = ng_parse::Reassembly::starting_at(0);
    for segment in data.chunks(17).take(1024) {
        if let Some((offset, payload)) = segment.split_at_checked(2) {
            let pos = u16::from_le_bytes([offset[0], offset[1]]) as u32;
            let _ = window.push(pos, payload);
        }
    }
});
