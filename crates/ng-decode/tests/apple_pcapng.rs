use ng_decode::{ApplePcapNg, PCAPNG_SECTION};
use std::io::{Cursor, ErrorKind};

// The section byte order applies to both the fixed fields and every option.
fn block(tag: u32, body: &[u8], big: bool) -> Vec<u8> {
    let u32 = |n: u32| {
        if big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let size = u32((body.len() + 12) as u32);
    [u32(tag).as_slice(), &size, body, &size].concat()
}
fn section(big: bool, name: &[u8; 4], pid: u32) -> Vec<u8> {
    let u32 = |n: u32| {
        if big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let u16 = |n: u16| {
        if big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let shb = [u32(0x1a2b3c4d).as_slice(), &u16(1), &u16(0), &[0xff; 8]].concat();
    let mut output = block(u32::from_le_bytes(PCAPNG_SECTION), &shb, big);
    output.extend(block(12345, &[], big));
    let idb = [
        u16(101).as_slice(),
        &u16(0),
        &u32(256),
        &u16(2),
        &u16(4),
        name,
        &u16(9),
        &u16(1),
        &[9, 0, 0, 0],
    ]
    .concat();
    output.extend(block(1, &idb, big));
    let pib = [u32(pid).as_slice(), &u16(2), &u16(4), b"task"].concat();
    output.extend(block(0x80000001, &pib, big));
    let epb = [
        u32(0).as_slice(),
        &u32(0),
        &u32(100_123_000),
        &u32(1),
        &u32(100),
        &[0x45, 0, 0, 0],
        &u16(2),
        &u16(4),
        &u32(2),
        &u16(0x8001),
        &u16(4),
        &u32(0),
        &u16(0x8004),
        &u16(4),
        &u32(7),
    ]
    .concat();
    output.extend(block(6, &epb, big));
    output
}

#[test]
fn mixed_endian_sections_reset_process_indices_and_timestamp_resolution() {
    let data = [section(false, b"tun0", 77), section(true, b"ppp0", 88)].concat();
    let mut stream = ApplePcapNg::new(Cursor::new(data)).unwrap();
    for (name, pid) in [("tun0", 77), ("ppp0", 88)] {
        let pkt = stream.next_packet().unwrap().unwrap();
        assert_eq!(pkt.ts_us, 100_123);
        assert_eq!(pkt.data, [0x45]);
        assert_eq!(
            (pkt.tap.comm, pkt.tap.pid, pkt.tap.iface, pkt.tap.dlt),
            ("task", pid, name, 101)
        );
        assert_eq!(pkt.tap.flags, 2 | 0x4000 | 0x8000 | 0x10000);
    }
    assert!(stream.next_packet().unwrap().is_none());
}

#[test]
fn rejects_partial_blocks_unmatched_lengths_and_missing_process_references() {
    let good = section(false, b"utun", 5);
    let mut bad_length = good.clone();
    *bad_length.last_mut().unwrap() = 2;
    let mut bad_index = good.clone();
    let option = bad_index
        .windows(4)
        .rposition(|s| s == [1, 128, 4, 0])
        .unwrap();
    bad_index[option + 4] = 7;
    let mut bad_options = good.clone();
    bad_options[option + 2..option + 4].copy_from_slice(&u16::MAX.to_le_bytes());
    let mut huge = good[..28].to_vec();
    huge.extend([1, 0, 0, 0, 0xfc, 0xff, 0xff, 0x7f]);
    for damaged in [
        good[..good.len() - 1].to_vec(),
        bad_length,
        bad_index,
        bad_options,
        huge,
    ] {
        let mut stream = ApplePcapNg::new(Cursor::new(damaged)).unwrap();
        assert!(stream.next_packet().is_err());
    }
}

#[test]
fn fuzz_seeds_reach_delegation_section_reset_and_late_errors() {
    let delegated = include_bytes!("../../../fuzz/corpus/apple_pcapng/delegated");
    let mixed = include_bytes!("../../../fuzz/corpus/apple_pcapng/section-reset");
    for (data, has_second_section) in [(delegated.as_slice(), false), (mixed.as_slice(), true)] {
        let mut stream = ApplePcapNg::new(data).unwrap();
        let first = stream.next_packet().unwrap().unwrap();
        assert_eq!((first.tap.pid, first.tap.comm), (111, "worker"));
        assert_eq!((first.tap.epid, first.tap.ecomm), (222, "owner"));
        if has_second_section {
            let second = stream.next_packet().unwrap().unwrap();
            assert_eq!((second.tap.pid, second.tap.comm), (333, "client"));
            assert_eq!((second.tap.epid, second.tap.iface), (0, "ppp0"));
        }
        assert!(stream.next_packet().unwrap().is_none());
    }
    let unknown = include_bytes!("../../../fuzz/corpus/apple_pcapng/unknown-effective-index");
    let truncated = include_bytes!("../../../fuzz/corpus/apple_pcapng/truncated-trailer");
    for (data, kind) in [
        (unknown.as_slice(), ErrorKind::InvalidData),
        (truncated.as_slice(), ErrorKind::UnexpectedEof),
    ] {
        let mut stream = ApplePcapNg::new(data).unwrap();
        assert_eq!(stream.next_packet().err().unwrap().kind(), kind);
    }
}
