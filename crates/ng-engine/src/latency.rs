use serde_json::{Value, json};
use std::collections::VecDeque;

const MAX_SAMPLES: usize = 600;

#[derive(Default)]
pub(super) struct BatchLatency {
    pending: VecDeque<u64>,
    samples_us: VecDeque<u64>,
}

fn append(queue: &mut VecDeque<u64>, value: u64) {
    if queue.len() == MAX_SAMPLES {
        queue.pop_front();
    }
    queue.push_back(value);
}

impl BatchLatency {
    pub fn push(&mut self, earliest_us: u64) {
        append(&mut self.pending, earliest_us);
    }
    pub fn publish(&mut self, tick_us: u64) {
        for start in self.pending.drain(..) {
            if let Some(duration) = tick_us.checked_sub(start) {
                append(&mut self.samples_us, duration);
            }
        }
    }
    pub fn summary(&self) -> Value {
        let mut sorted: Vec<_> = self.samples_us.iter().copied().collect();
        sorted.sort_unstable();
        let percentile = |p: usize| {
            let index = sorted
                .len()
                .saturating_mul(p)
                .div_ceil(100)
                .checked_sub(1)?;
            Some(sorted[index] as f64 / 1000.)
        };
        json!({"p50":percentile(50),"p95":percentile(95),"samples":sorted.len()})
    }
}
