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
    let header = layout::NgFrameHeader {
        magic: 0x3146474e,
        abi_version: 2,
        engine_time_us: 2_000_000,
        source_kind: 2,
        ..Default::default()
    };
    for (name, window) in [
        ("frame_publish_changing_5k_of_100k", "live"),
        ("frame_publish_history_5k_of_100k", "5m"),
    ] {
        let mut changing = Engine::demo();
        let mut clock = header.engine_time_us;
        changing.demo_tick_profile(clock, "stress-5k");
        let response = changing.command(
            &serde_json::json!({"op":"view.set_window", "args":{"window":window}}).to_string(),
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&response).unwrap()["ok"],
            true
        );
        let mut changing_builder = model::FrameBuilder::default();
        changing_builder.publish(&changing, header);
        c.bench_function(name, |b| {
            b.iter_custom(|iterations| {
                let mut elapsed = std::time::Duration::ZERO;
                for _ in 0..iterations {
                    clock += 100_000;
                    changing.demo_tick_profile(clock, "stress-5k");
                    let start = std::time::Instant::now();
                    let frame = changing_builder.publish(
                        &changing,
                        layout::NgFrameHeader {
                            engine_time_us: clock,
                            ..header
                        },
                    );
                    elapsed += start.elapsed();
                    black_box(frame.view());
                }
                elapsed
            })
        });
    }
    let mut engine = Engine::demo();
    engine.demo_tick_profile(header.engine_time_us, "stress-5k");
    let mut builder = model::FrameBuilder::default();
    c.bench_function("frame_build_caps", |b| {
        b.iter(|| {
            let frame = builder.publish(&engine, header);
            black_box(frame.view());
        })
    });
    let indexed: Vec<_> = engine.frame_rows().collect();
    let dense = engine.flow_rows();
    let checksum = |r: &ng_engine::FlowRow| r.bytes_down.wrapping_add(r.bytes_up);
    c.bench_function("frame_scan_id_index", |b| {
        b.iter(|| {
            black_box(
                engine
                    .frame_rows()
                    .map(checksum)
                    .fold(0u64, u64::wrapping_add),
            )
        })
    });
    c.bench_function("frame_scan_hash_table", |b| {
        b.iter(|| {
            black_box(
                engine
                    .unordered_frame_rows()
                    .map(checksum)
                    .fold(0u64, u64::wrapping_add),
            )
        })
    });
    c.bench_function("frame_scan_borrowed", |b| {
        b.iter(|| {
            black_box(
                indexed
                    .iter()
                    .copied()
                    .map(checksum)
                    .fold(0u64, u64::wrapping_add),
            )
        })
    });
    c.bench_function("frame_scan_dense", |b| {
        b.iter(|| black_box(dense.iter().map(checksum).fold(0u64, u64::wrapping_add)))
    });
    c.bench_function("frame_build_borrowed", |b| {
        b.iter(|| {
            black_box(
                builder
                    .build(indexed.iter().copied(), header, engine.frame_filter())
                    .view(),
            )
        })
    });
    c.bench_function("frame_build_dense", |b| {
        b.iter(|| {
            black_box(
                builder
                    .build(dense.iter(), header, engine.frame_filter())
                    .view(),
            )
        })
    });
    let mut apps = builder.build_for_engine(&engine, header).apps;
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
