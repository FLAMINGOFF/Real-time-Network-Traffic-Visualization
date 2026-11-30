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
