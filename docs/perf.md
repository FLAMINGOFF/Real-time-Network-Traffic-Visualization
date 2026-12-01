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

## Reproduce the synthetic measurements

Use two checkouts and the same Rust toolchain. Run the builds before timing, then compare the binaries on an otherwise quiet Mac.

```sh
python3 scripts/measure-cpu.py build /path/to/baseline build/perf/baseline
python3 scripts/measure-cpu.py build /path/to/candidate build/perf/candidate
python3 scripts/measure-cpu.py compare build/perf/baseline build/perf/candidate build/perf/comparison.json
```

The comparison runs baseline, candidate, candidate, baseline. Each fresh process maintains 100,000 UDP flows for 720 individually timed calls to `advance`. Each call follows 1,000 rotating packet updates. The frame benchmarks use the actual publisher and update 5,000 of 100,000 resident flows between timed publications. For each Criterion workload the JSON records the iteration count and elapsed nanoseconds for each sample. Divide elapsed time by iterations for a sample mean. The report also records source and binary hashes and system-wide swap-in counters.

On a Mac with an active display and the project build tools installed, run the following from the checkout. The display test opens a 1600×1000-pixel stress window for nine seconds, polls new synthetic engine frames, and switches between globe and stars every two seconds. The renderer requests High quality with labels and bloom. The output includes actual drawable timestamps, GPU command-buffer execution times, main-thread draw times and first-presentation age for each observed engine sequence. The draw timer includes drawable acquisition. Interval percentiles include missed refreshes. The synthetic timing starts at engine production. A capture-to-screen acceptance test also needs a timestamp from the capture source.

```sh
python3 scripts/measure-presentation.py display
python3 scripts/measure-presentation.py summarize build/presented-stress.json
python3 scripts/measure-presentation.py launch /path/to/NetGlobe.app --samples 3
```

The launch command starts a fresh app process in normal demo mode and measures from immediately before spawn through the first presented scene. It leaves the filesystem cache uncontrolled. The cold-launch acceptance row above requires the installed signed release candidate with its approved helper.

## Hosted macOS candidate, 30 November 2026

GitHub Actions measured commit `cf1ad1bc8ee423defd5d798c0378fd29753174e3` on a 3-vCPU, 7 GiB arm64 VirtualMac2,1 with macOS 26.7.2 and Xcode 26.3. The SHA-256 of the original engine and capture artifact is `8f370792fc6be74bf939728f91273fcadc7217c3d5c71daa326947ff6507ad07`. [Workflow](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46412611357) · [Runner configuration](measurements/macos26-46412611357/configuration.txt)

The resident engine held 100,000 UDP flows for 720 ticks. Each 100 ms of simulated time delivered 1,000 records before the timed call to `advance`. Individual calls took 3.30 ms at p50, 7.32 ms at p95 and 8.97 ms at p99, with a 17.44 ms maximum. This run meets the 10 ms resident-tick p99 target on the hosted configuration. [Raw tick timings](measurements/macos26-46412611357/tick-latency.json)

Criterion measured the following workloads in release mode. Each percentile describes ten per-sample means. The fresh-engine benchmark creates and fills a new engine before each timed `advance`. Its p99 was 33.05 ms. [Criterion results](measurements/macos26-46412611357/criterion.json)

| CPU workload | p50 | p99 |
| --- | ---: | ---: |
| Ingest 1,024 packet records | 1.14 ms (895,873 records/s) | 1.25 ms |
| Advance a freshly populated 100,000-flow engine | 18.84 ms | 33.05 ms |
| Publish the capped render frame | 14.18 ms | 20.95 ms |
| Publish a live frame after 5,000 of 100,000 flows change | 13.91 ms | 20.11 ms |
| Publish the 5-minute window after the same rotating updates | 17.73 ms | 20.48 ms |
| Lay out 600 stars with 3,000 edges | 1.02 ms | 1.12 ms |
| Sort 100,000 connections and return a fresh 500-row page | 8.08 ms | 15.63 ms |

The loopback harness sustained each rate for 60 seconds. At 1 Gbit/s the helper received about 19,003 records/s, reported zero drops and used 11.76% of one core. The design's small-packet workload calls for roughly 130,000 packets/s. At 5 Gbit/s the kernel reported 533 drops. Interface, client and record drop counters stayed at zero in both runs. [Capture counters](measurements/macos26-46412611357/capture.jsonl)

| Received rate | Captured records | Kernel drops | Helper CPU, one-core basis | Final RSS |
| --- | ---: | ---: | ---: | ---: |
| 0.99994 Gbit/s | 1,140,200 | 0 | 11.76% | 21.25 MiB |
| 4.99988 Gbit/s | 5,602,174 | 533 | 41.58% | 25.66 MiB |

All three native XCTest performance cases passed on the arm64 runner. Five timed samples in the Debug app averaged 385 ms to fetch and decode 500 rows through the Swift client, 32 ms to update and upload the stress scene, and 15 ms to render the 1600×1000 labeled globe offscreen. Physical display frame intervals and reference-machine GPU execution times still require a presentation trace. [Native measurement job](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46412611357/job/141827109322)

## Earlier hosted macOS measurements, 30 November 2026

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

## Resident engine on Apple M3, 30 November 2026

On macOS 27.2 with 8 GiB of RAM, `cargo bench --locked -p ng-engine --bench tick_latency` timed 720 individual calls to `advance` on one engine per process. Each 100 ms of simulated time updated 1,000 of 100,000 existing UDP flows. Baseline and candidate used the same workload. Each p99 is the nearest-rank percentile of the 720 wall-clock samples.

| Process order | Baseline p99 | Candidate p99 | System swap-in during baseline / candidate |
| --- | ---: | ---: | ---: |
| Baseline, then candidate | 5.89 ms | 43.48 ms | 76 / 414 MiB |
| Candidate, then baseline | 121.12 ms | 56.24 ms | 590 / 362 MiB |

Both candidate runs exceeded the 10 ms target. The second process in each pair had more system-wide swap-in and a higher p99. Relative speed under these conditions varied with run order. [Source fingerprints, raw samples and development trials](measurements/m3-macos27-20261130/tick-latency.json)

Separate engine-only processes loaded the same data and applied a single update. For the UDP workload, baseline and candidate physical footprints were 290.7 and 129.9 MiB. For the 100,000-flow, 5,000-route demo they were 308.0 and 145.6 MiB. The experiment excludes the GUI, renderer, capture helper and writable history store. Full-application memory acceptance remains pending. [Raw process and allocator counters](measurements/m3-macos27-20261130/engine-memory.json)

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
