// Exercise the same builder and C layout as the static library.
#[allow(dead_code)]
#[path = "../src/layout.rs"]
mod layout;
#[path = "../src/model.rs"]
mod model;

use criterion::{Criterion, criterion_group, criterion_main};
use ng_engine::Engine;
use std::hint::black_box;

fn measure(c: &mut Criterion) {
    let mut engine = Engine::demo();
    engine.demo_tick_profile(2_000_000, "stress-5k");
    c.bench_function("frame_build_caps", |b| {
        b.iter(|| {
            let frame = model::NgFrame::build(engine.render_rows(), layout::NgFrameHeader::default());
            black_box(frame.view());
        })
    });
}

criterion_group! { name = benches; config = Criterion::default().sample_size(10); targets = measure }
criterion_main!(benches);
