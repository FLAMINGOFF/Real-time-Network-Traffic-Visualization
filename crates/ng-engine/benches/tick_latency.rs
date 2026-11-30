mod support;

use ng_engine::Engine;
use serde_json::json;
use std::hint::black_box;
use std::time::Instant;
use support::packet;

const FLOWS: u32 = 100_000;
const RECORDS_PER_TICK: u32 = 1_000;
const TICKS: u32 = 720;
const STEP_US: u64 = 100_000;

fn main() {
    let mut engine = Engine::new();
    let mut now = 1_000_000;
    for index in 0..FLOWS {
        engine.ingest(packet(index, now));
    }

    // Keep one engine alive through second samples and a full minute flush.
    // Deliver each batch just before its boundary so ingest does not trigger
    // the measured advance itself. Every connection is refreshed in ten seconds.
    let mut samples = Vec::with_capacity(TICKS as usize);
    for tick in 0..TICKS {
        now += STEP_US;
        let start = (tick * RECORDS_PER_TICK) % FLOWS;
        for offset in 0..RECORDS_PER_TICK {
            engine.ingest(packet((start + offset) % FLOWS, now - 1));
        }
        let begin = Instant::now();
        engine.advance(black_box(now));
        samples.push(begin.elapsed().as_nanos() as u64);
    }
    assert_eq!(
        engine.frame_id_range(),
        Some((1, u64::from(FLOWS), FLOWS as usize))
    );

    let mut sorted = samples.clone();
    sorted.sort_unstable();
    let percentile_ms =
        |percent: usize| sorted[(samples.len() * percent).div_ceil(100) - 1] as f64 / 1e6;
    println!(
        "{}",
        json!({
            "flows": FLOWS, "recordsPerTick": RECORDS_PER_TICK, "stepUs": STEP_US,
            "p50Ms": percentile_ms(50), "p95Ms": percentile_ms(95),
            "p99Ms": percentile_ms(99), "maxMs": percentile_ms(100), "samplesNs": samples,
        })
    );
}
