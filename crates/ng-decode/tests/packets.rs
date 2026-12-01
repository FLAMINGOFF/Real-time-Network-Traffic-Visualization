use ng_decode::{DecodeError, Decoder, Dir, PcapPacket, PcapReader, PcapWriter, parse_pktap};
fn datagram(payload: &[u8]) -> Vec<u8> {
    let n = payload.len() + 28;
    let mut v = vec![0; n];
    v[0] = 0x45;
    v[2..4].copy_from_slice(&(n as u16).to_be_bytes());
    v[8] = 64;
    v[9] = 17;
    v[12..16].copy_from_slice(&[192, 0, 2, 1]);
    v[16..20].copy_from_slice(&[198, 51, 100, 3]);
    v[20..22].copy_from_slice(&50000u16.to_be_bytes());
    v[22..24].copy_from_slice(&53u16.to_be_bytes());
    v[24..26].copy_from_slice(&((payload.len() + 8) as u16).to_be_bytes());
    v[28..].copy_from_slice(payload);
    v
}
#[test]
fn pktap_v1_v2_and_vlan_preserve_process_metadata() {
    let ip = datagram(b"fixture");
    let mut eth = vec![0; 18];
    eth[12..14].copy_from_slice(&0x8100u16.to_be_bytes());
    eth[16..18].copy_from_slice(&0x800u16.to_be_bytes());
    eth.extend(ip);
    for v2 in [false, true] {
        let mut p = if v2 {
            let mut h = vec![0; 44];
            h[0] = 44;
            h[3] = 40;
            h[6] = 1;
            h[28] = 17;
            h[36..40].copy_from_slice(&0x80002u32.to_le_bytes());
            h[40..43].copy_from_slice(b"en0");
            h
        } else {
            let mut h = vec![0; 108];
            h[0] = 108;
            h[4] = 1;
            h[8] = 1;
            h[12..15].copy_from_slice(b"en0");
            h[36] = 2;
            h[52] = 17;
            h
        };
        p.extend_from_slice(&eth);
        let record = Decoder::default().decode(258, &p, 1).unwrap();
        assert_eq!(record.dir, Dir::Out);
        assert_eq!(record.iface, "en0");
        assert_eq!(record.pid, 17);
        assert_eq!(record.sport, 50000);
        assert_eq!(record.payload, b"fixture");
        for end in 0..p.len() {
            let _ = Decoder::default().decode(258, &p[..end], 1);
        }
    }
    let mut bad = vec![0; 40];
    bad[0] = 40;
    bad[36..40].copy_from_slice(&0x80000u32.to_le_bytes());
    bad[3] = 250;
    assert!(parse_pktap(&bad).is_err());
}
#[test]
fn ppp_tunnel_ip_survives_address_control_and_protocol_compression() {
    let ipv4 = datagram(b"tunnel");
    for prefix in [
        &[0xff, 3, 0, 0x21][..],
        &[0, 0x21],
        &[0x21],
        &[0xff, 3, 0x21],
    ] {
        let frame = [prefix, &ipv4].concat();
        let packet = Decoder::default().decode(9, &frame, 1).unwrap();
        assert_eq!(packet.payload, b"tunnel");
    }
    let mut ipv6 = vec![0; 48];
    ipv6[0] = 0x60;
    ipv6[4..6].copy_from_slice(&8u16.to_be_bytes());
    ipv6[6] = 17;
    ipv6[44..46].copy_from_slice(&8u16.to_be_bytes());
    let frame = [&[0, 0x57][..], &ipv6].concat();
    assert!(
        Decoder::default()
            .decode(9, &frame, 1)
            .unwrap()
            .src
            .is_ipv6()
    );
    assert!(matches!(
        Decoder::default().decode(9, &[0xc0, 0x21], 1),
        Err(DecodeError::Unsupported)
    ));
}
#[test]
fn lengths_and_fragment_ranges_are_bounded() {
    let mut ip = datagram(&[1; 16]);
    ip[2..4].copy_from_slice(&36u16.to_be_bytes());
    ip[6] = 0x20;
    let mut dec = Decoder::default();
    let first = dec.decode(101, &ip, 1).unwrap();
    assert_eq!(first.ip_len, 36);
    let mut tail = ip[..28].to_vec();
    tail[2..4].copy_from_slice(&28u16.to_be_bytes());
    tail[6..8].copy_from_slice(&2u16.to_be_bytes());
    let p = dec.decode(101, &tail, 2).unwrap();
    assert_eq!(p.dport, 53);
    assert!(p.payload.is_empty());
    assert_eq!(p.flags & 16, 16);
    assert!(matches!(
        dec.decode(101, &tail, 3),
        Err(DecodeError::Malformed)
    ));
    assert!(matches!(
        dec.decode(101, &tail, 30_000_002),
        Err(DecodeError::OrphanFragment)
    ));
    let mut v6 = vec![0; 40 + 9 * 8 + 8];
    v6[0] = 0x60;
    v6[4..6].copy_from_slice(&80u16.to_be_bytes());
    v6[6] = 60;
    for i in 0..9 {
        v6[40 + i * 8] = 60;
    }
    assert!(matches!(
        dec.decode(101, &v6, 0),
        Err(DecodeError::Malformed)
    ));
}
#[test]
fn reader_streams_records_and_rejects_partial_headers() {
    let mut bytes = vec![];
    let packet = PcapPacket {
        ts_us: 1_000_999,
        original_len: 42,
        data: datagram(b"x"),
    };
    let mut writer = PcapWriter::new(&mut bytes, 101, 4096).unwrap();
    writer.write_packet(&packet).unwrap();
    let mut reader = PcapReader::new(&bytes[..]).unwrap();
    let copy = reader.next_packet().unwrap().unwrap();
    assert_eq!(copy.ts_us, packet.ts_us);
    assert_eq!(copy.data, packet.data);
    assert!(reader.next_packet().unwrap().is_none());
    for n in 25..bytes.len() {
        let mut truncated = PcapReader::new(&bytes[..n]).unwrap();
        assert!(truncated.next_packet().is_err());
    }
    bytes[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(PcapReader::new(&bytes[..]).unwrap().next_packet().is_err());
}
