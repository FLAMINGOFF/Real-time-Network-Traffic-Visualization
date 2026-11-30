// Exercise the same builder and C layout as the static library.
#[allow(dead_code)]
#[path = "../src/layout.rs"]
mod layout;
#[allow(dead_code)]
#[path = "../src/model.rs"]
mod model;
use model::starmap;

use criterion::{Criterion, criterion_group, criterion_main};
use ng_engine::Engine;
use std::hint::black_box;

fn measure(c: &mut Criterion) {
    let mut engine = Engine::demo();
    engine.demo_tick_profile(2_000_000, "stress-5k");
    let mut builder = model::FrameBuilder::default();
    let header = layout::NgFrameHeader {
        magic: 0x3146474e,
        abi_version: 2,
        engine_time_us: engine.now_us(),
        source_kind: 2,
        ..Default::default()
    };
    c.bench_function("frame_build_caps", |b| {
        b.iter(|| {
            let frame = builder.build_for_engine(&engine,header);
            black_box(frame.view());
        })
    });
    let mut apps = builder
        .build_for_engine(&engine,header)
        .apps;
    let hashes: Vec<_> = apps
        .iter()
        .map(|a| xxhash_rust::xxh64::xxh64(&a.app_id.to_le_bytes(), 0))
        .collect();
    let mut entities: Vec<_> = (0..600)
        .map(|id| layout::NgStarEntity {
            id,
            ..Default::default()
        })
        .collect();
    let edges: Vec<_> = (0..3000)
        .map(|i| layout::NgStarEdge {
            app_slot: (i % 600 * 7 + i / 600 * 97) % 1000,
            entity_index: i % 600,
            up_bps: (i + 1) as f32,
            ..Default::default()
        })
        .collect();
    let mut layout = starmap::StarLayout::default();
    c.bench_function("starmap_600", |b| {
        b.iter(|| {
            layout.update(
                header.engine_time_us,
                &mut apps,
                &hashes,
                &mut entities,
                &edges,
            );
            black_box(&entities);
        })
    });
}

criterion_group! { name = benches; config = Criterion::default().sample_size(10); targets = measure }
criterion_main!(benches);
