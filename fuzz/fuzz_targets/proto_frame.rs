#![no_main]
use libfuzzer_sys::fuzz_target;
fuzz_target!(|data: &[u8]| {
    if let Some((header, payload)) = data.split_at_checked(8)
        && let Ok(header) = header.try_into()
        && let Ok((kind, len)) = ng_proto::parse_header(header)
        && len as usize == payload.len()
    {
        if kind < 128 {
            let _ = ng_proto::decode_client(kind, payload);
        } else {
            let _ = ng_proto::decode_helper(kind, payload);
        }
    }
});
