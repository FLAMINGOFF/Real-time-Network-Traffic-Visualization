use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use ng_engine::ng_proto::{Dir, PacketRecord};
use ng_engine::{Engine, Packet};
use std::hint::black_box;
use std::net::Ipv4Addr;

fn packet(index: u32, time: u64) -> Packet {
    Packet {
        new_interface: None,
        ts_us: time,
        comm: String::new(),
        record: PacketRecord {
            ts_off_us: 0,
            iface: 1,
            dir: Dir::Out,
            proto: 17,
            src: Ipv4Addr::new(10, 0, 0, 1).into(),
            dst: Ipv4Addr::from(0xc6120000 + index).into(),
            sport: 51000,
            dport: 443,
            ip_len: 96,
            l4_len: 76,
            tcp: None,
            pid: 0,
            epid: 0,
            flags: 0,
            payload: None,
        },
    }
}

fn measure(c: &mut Criterion) {
    c.bench_function("flows_list_fresh_500_of_100k", |b| {
        let mut engine = Engine::new();
        engine.demo_tick_profile(1_000_000,"stress-5k");
        let query = r#"{"op":"flows.list","args":{"sort":{"key":"rate","desc":true},"filter":{"text":"","state":"all"},"offset":0,"limit":500}}"#;
        b.iter(|| black_box(engine.query(black_box(query))));
    });
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/geo");
    let geo =
        ng_geo::GeoDb::open(&fixtures, Some(&fixtures.join("GeoIP2-Country-Test.mmdb"))).unwrap();
    let ip = "81.2.69.142".parse().unwrap();
    assert_eq!(geo.lookup(ip, "en").country.as_deref(), Some("GB"));
    c.bench_function("geo_lookup", |b| {
        b.iter(|| black_box(geo.lookup(black_box(ip), "en")))
    });
    let trackers = ng_intel::TrackerList::builtin();
    let host = "www.google-analytics.com";
    assert!(trackers.matches(host));
    c.bench_function("tracker_match", |b| {
        b.iter(|| black_box(trackers.matches(black_box(host))))
    });
    c.bench_function("ingest_pps", |b| {
        b.iter_batched_ref(
            Engine::new,
            |engine| {
                for index in 0..1024 {
                    engine.ingest(black_box(packet(index, 1_000_000)));
                }
            },
            BatchSize::SmallInput,
        )
    });
    c.bench_function("tick_100k", |b| {
        b.iter_batched_ref(
            || {
                let mut engine = Engine::new();
                for index in 0..100_000 {
                    engine.ingest(packet(index, 1_000_000));
                }
                engine
            },
            |engine| engine.advance(black_box(2_000_000)),
            BatchSize::PerIteration,
        )
    });
}

criterion_group! { name = benches; config = Criterion::default().sample_size(10); targets = measure }
criterion_main!(benches);
