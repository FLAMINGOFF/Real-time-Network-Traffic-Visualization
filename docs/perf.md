# Performance measurements

Use a release-optimized build on the reference Mac. Record exact commit, chip, RAM, macOS, display resolution, refresh rate and power mode alongside every trace. A hosted runner's timings describe that runner only.

| Measurement | Workload and method | Acceptance target |
| --- | --- | --- |
| GPU and frame presentation | Run `stress-5k` at High quality in globe, star map and transition modes. Capture Metal System Trace and sample command-buffer execution and displayed-frame intervals. | GPU p95 ≤ 8 ms, main-thread draw p95 ≤ 2 ms, presentation interval p99 ≤ 16.7 ms |
| Capture | Run the local throughput harness and record the start and end helper counters and CPU times. | 60 seconds at 1 Gbit/s, zero kernel drops, helper CPU ≤ 50% of one core |
| Capture to display | Correlate timestamped capture input with the first presented frame showing it. | p95 ≤ 300 ms |
| Engine | Run `make bench` on a quiet system and retain the Criterion estimates for ingestion, tick, frame construction and star layout. | ≥ 200,000 records/s, 100,000-flow tick p99 ≤ 10 ms |
| Memory and idle | Measure process footprint with normal and stress data. Hide the window and observe CPU and GPU work. | App ≤ 200 MB typical and ≤ 600 MB worst case, helper < 64 MB, hidden app CPU ≤ 3% |
| Cold launch | Launch the signed release candidate from Applications with the approved helper and trace through the first visible globe frame. | ≤ 1.5 seconds |

Store the Instruments trace and raw measurement files with the milestone verification. Reference-machine measurements are pending.

## Windows CPU profiling, 30 November 2026

Criterion ran on an Intel Core i7-12700H with Rust 1.94.0 using `cargo bench --locked -p ng-ffi --bench frame -- --quick`. The fixed `stress-5k` workload contains 100,000 flows, 5,000 arcs and 2,000 nodes. Values below are Criterion point estimates for this development machine. The short run measures wall time and has no GPU or live capture component.

| Measurement | Time |
| --- | ---: |
| Read byte counters using the ordered flow ID index and a socket-key hash lookup per flow | 17.48 ms |
| Read the same counters by scanning occupied hash-table slots | 0.34 ms |
| Read the same counters from ordered, borrowed row references | 0.61 ms |
| Read the same counters from a dense array of cloned flow rows | 0.27 ms |
| Build the complete frame through the engine entry point | 43.28 ms |
| Build the complete frame from preindexed row references | 43.12 ms |
| Build the complete frame from dense flow rows prepared before timing | 32.89 ms |
| Calculate star positions for 600 entities and 3,000 edges | 0.96 ms |

The engine frame builder now scans the flow table once and places row references in ascending flow ID order. For sparse ID ranges it sorts numeric IDs. This preserves deterministic replay. TCP connections that share an application, location, service and endpoint are grouped before their totals are distributed to the rendered arcs, nodes and star edges. Window history records byte deltas during live viewing. Only a windowed view counts the still-active connections inside historical routes.

The full-frame and star-layout measurements exceed the design budgets on this host. Moving all rows into a dense array and filling that array every tick would introduce additional work outside the 32.89 ms diagnostic. An implementation with cached route membership would need to invalidate the relevant entries on process attribution, DNS naming, geo enrichment, proxy correlation and view changes while preserving exact replay results. Reference Mac acceptance still requires the tests above.
