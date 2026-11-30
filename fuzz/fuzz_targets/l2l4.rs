#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    let Some((&selector, frame)) = data.split_first() else {
        return;
    };
    let links = [0, 1, 101, 108, 149, 258];
    let _ = ng_decode::Decoder::default().decode(links[selector as usize % links.len()], frame, 0);
});
