#![no_main]
use libfuzzer_sys::fuzz_target;
use ng_decode::{ApplePcapNg, MAX_PCAP_PACKET};
use std::io::{self, Read};

// A FIFO can split any header, option or block trailer across reads.
struct ShortReads<'a>(&'a [u8]);

impl Read for ShortReads<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(7);
        self.0.read(&mut buf[..n])
    }
}

fuzz_target!(|data: &[u8]| {
    // Bound work for both metadata-only streams and streams of minimum-size packets.
    let data = &data[..data.len().min(64 * 1024)];
    let Ok(mut stream) = ApplePcapNg::new(ShortReads(data)) else {
        return;
    };
    let mut packets = 0;
    while let Ok(Some(packet)) = stream.next_packet() {
        packets += 1;
        // Every enhanced packet consumes a 12-byte block envelope and 20 fixed bytes.
        assert!(packets <= data.len() / 32);
        assert!(packet.data.len() <= MAX_PCAP_PACKET);
        assert_eq!(packet.tap.flags & 4 != 0, packet.tap.epid > 0);
    }
});
