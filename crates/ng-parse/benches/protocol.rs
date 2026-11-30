use criterion::{Criterion, criterion_group, criterion_main};
use ng_parse::{Parsed, QuicInitial};
use std::hint::black_box;

fn protocol(c: &mut Criterion) {
    // The checked-in PKTAP capture contains a DNS reply and a split TCP ClientHello.
    // Decode and join the fixed input once, outside the timed parser iterations.
    let bytes = include_bytes!("../../../fixtures/pcap/synthetic-safari-browse.pcap");
    let mut source = ng_testkit::PcapReader::new(&bytes[..]).unwrap();
    let mut decoder = ng_decode::Decoder::default();
    let mut hello = Vec::new();
    let mut dns = Vec::new();
    while let Some(frame) = source.next_packet().unwrap() {
        let p = decoder
            .decode(source.dlt, &frame.data, frame.ts_us)
            .unwrap();
        if p.proto == 6 && p.dport == 443 {
            hello.extend_from_slice(p.payload);
        }
        if p.proto == 17 && p.sport == 53 {
            dns.extend_from_slice(p.payload);
        }
    }
    let quic = include_bytes!("../tests/vectors/rfc9001-client-initial.bin");
    assert!(matches!(ng_parse::client_hello(&hello), Parsed::Done(_)));
    assert!(matches!(QuicInitial::default().push(quic), Parsed::Done(_)));
    assert!(ng_parse::dns_message(&dns).is_some());
    c.bench_function("clienthello", |b| {
        b.iter(|| black_box(ng_parse::client_hello(black_box(&hello))))
    });
    c.bench_function("quic_initial", |b| {
        b.iter(|| black_box(QuicInitial::default().push(black_box(quic))))
    });
    c.bench_function("dns", |b| {
        b.iter(|| black_box(ng_parse::dns_message(black_box(&dns))))
    });
}
criterion_group!(benches, protocol);
criterion_main!(benches);
