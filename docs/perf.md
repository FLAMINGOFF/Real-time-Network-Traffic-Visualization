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

## Hosted macOS measurements, 30 November 2026

The GitHub arm64 runner used macOS 26.7.2, Xcode 26.3 and a VirtualMac2,1 with 3 virtual CPUs and 7 GiB of RAM. The build used the PR merge commit `3da6e3398e58e9a04fe4a9235a3c8ee702e422d3`. Criterion collected 10 samples per benchmark. Percentiles here describe sorted per-sample mean times. [Workflow and logs](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46400075089) · [Runner configuration](measurements/macos26-46400075089/configuration.txt) · [Criterion results](measurements/macos26-46400075089/criterion.json)

| CPU workload | Median | p99 |
| --- | ---: | ---: |
| Ingest 1,024 packet records | 1.35 ms (758,057 records/s) | 1.66 ms |
| Advance the engine with 100,000 flows | 39.63 ms | 50.64 ms |
| Build the capped render frame | 60.90 ms | 65.89 ms |
| Lay out 600 stars with 3,000 edges | 1.23 ms | 1.45 ms |

The CLI throughput harness generated TCP traffic on loopback for 60 seconds at each rate. The helper reported zero kernel, interface, client and record drops in both runs. Loopback segmentation on this runner yielded approximately 18,578 and 94,011 captured records/s respectively. The design's small-packet workload specifies about 130,000 packets/s at 1 Gbit/s. [Original capture counters](measurements/macos26-46400075089/capture.jsonl)

| Received rate | Captured records | Helper CPU, one-core basis | RSS at end |
| --- | ---: | ---: | ---: |
| 0.99995 Gbit/s | 1,114,690 | 7.96% | 25.74 MiB |
| 4.99988 Gbit/s | 5,640,680 | 31.12% | 26.50 MiB |

Run `make swift-bench` on a Mac to measure 500-row queries, instance uploads and a 1600×1000 offscreen rendering of the labeled stress globe. XCTest records elapsed time, CPU and memory in its result bundle.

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

After connecting the four-buffer pool, the same host ran `cargo bench --locked -p ng-ffi --bench frame -- frame_build_caps --quick` through the publisher that production uses. The estimate was 58.38 ms (55.98–58.97 ms interval). This run includes the newer frame flags and VM/NAT filtering. A separate unit test holds all four frames, checks one fallback allocation and verifies that releasing a slot allows all six output arrays to reuse their addresses.
