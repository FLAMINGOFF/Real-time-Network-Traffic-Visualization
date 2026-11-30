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
