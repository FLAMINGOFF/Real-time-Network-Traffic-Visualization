# Performance measurements

Use a release-optimized build on the reference Mac. Record exact commit, chip, RAM, macOS, display resolution, refresh rate and power mode alongside every trace. A hosted runner's timings describe that runner only.

| Measurement | Workload and method | Acceptance target |
| --- | --- | --- |
| GPU and frame presentation | Run `stress-5k` at High quality in globe, star map and transition modes. Capture Metal System Trace and sample command-buffer execution and displayed-frame intervals. | GPU p95 ≤ 8 ms, main-thread draw p95 ≤ 2 ms, presentation interval p99 ≤ 16.7 ms |
| Capture | Run the local throughput harness and record the start and end helper counters and CPU times. | 60 seconds at 1 Gbit/s, zero kernel drops, helper CPU ≤ 50% of one core |
| Authorized live capture to display | On the installed public build, authorize terminal capture and correlate a controlled packet timestamp with the first presented frame containing that packet. | p95 ≤ 300 ms |
| Engine | Run `make bench` on a quiet system and retain the Criterion estimates for ingestion, tick, frame construction and star layout. | ≥ 200,000 records/s, 100,000-flow tick p99 ≤ 10 ms |
| Memory and idle | Measure process footprint with normal and stress data. Hide the window and observe CPU and GPU work. | App ≤ 200 MB typical and ≤ 600 MB worst case, helper < 64 MB, hidden app CPU ≤ 3% |
| Public ad-hoc app cold launch | Launch the installed Release app from Applications with no capture authorization and trace through the first visible globe frame. Record the cold-cache procedure and the app hash. | ≤ 1.5 seconds |

Store the Instruments trace and raw measurement files with the milestone verification. The design does not name an exact reference Mac SKU, resolution or refresh rate. Record those conditions before using a run for reference-machine acceptance.

## Automatic render quality on Apple M3

The default Auto setting observes command-buffer GPU duration and consecutive drawable presentation timestamps in one-second windows. The nearest-rank p95 of either signal can drop one tier. At 60 Hz the thresholds are 8 ms GPU or 16.7 ms display. At 120 Hz the GPU limit is 6.25 ms and the display limit is 8.35 ms. Low @ 30 compares display intervals with 33.4 ms. Changes are at least 10 seconds apart. Recovery requires 30 consecutive windows within the current display cadence and below 35% of the next tier’s GPU frame budget. Missing GPU evidence, hidden windows, pause and reduced motion cannot accrue recovery credit. Manual High, Medium and Low keep their selected quality and cadence under nominal power and temperature. Serious thermal pressure lowers one tier and prevents recovery. Critical temperature or system Low Power Mode caps the renderer at Low @ 30.

Three foreground runs per fixed tier used the same 1600 × 1000 scene, 100,000 active flows, 5,000 installed globe routes and 3,000 installed star links. High submitted 5,000 globe routes at 64 configured segments, 4× coverage and two bloom levels. Medium submitted 5,000 at 48 segments, 4× and one bloom level. Low submitted the last 2,000 globe routes at 32 segments, 1× and no bloom. The star-map endpoint submitted 3,000 links at High and Medium and 2,000 at Low. The 30 Hz test supplied the low-power flag to the production tier selector inside the benchmark process. System Low Power Mode was off. All thirteen runs reported fair thermal state (1). The built-in 60 Hz display supported High @ 60. High @ 120 hardware selection is covered by unit tests. The single Auto run included additional transitions followed by a sustained star-map interval to exercise recovery. Across all runs, 10,579 submitted draws completed on the GPU and presented in the foreground. [Raw foreground recordings](measurements/m3-macos27-20261202/dynamic-quality/) · [Actual attachments, per-draw instance counts and source hashes](measurements/m3-macos27-20261202/dynamic-quality/summary.json)

| Quality and requested Hz | Scene | GPU p95 (ms) | Main draw p95 (ms) | Display interval p99 (ms) |
| --- | --- | ---: | ---: | ---: |
| High @ 60 | Globe | 9.657–9.762 | 1.131–1.278 | 16.667–16.667 |
| High @ 60 | Star map | 5.185–5.453 | 0.935–0.979 | 16.667–16.667 |
| High @ 60 | Transition | 12.337–12.778 | 0.798–0.879 | 16.667–16.668 |
| Medium @ 60 | Globe | 9.737–9.874 | 1.123–1.163 | 16.667–16.667 |
| Medium @ 60 | Star map | 3.663–4.878 | 0.868–0.927 | 16.667–16.667 |
| Medium @ 60 | Transition | 9.980–13.192 | 0.704–0.804 | 16.667–16.667 |
| Low @ 60 | Globe | 4.050–4.995 | 0.718–0.923 | 16.667–16.667 |
| Low @ 60 | Star map | 1.521–2.355 | 0.560–0.580 | 16.667–16.667 |
| Low @ 60 | Transition | 5.088–5.716 | 0.412–0.453 | 16.667–16.667 |
| Low @ 30 | Globe | 3.392–3.656 | 1.002–1.216 | 33.334–33.334 |
| Low @ 30 | Star map | 1.792–2.551 | 0.686–0.751 | 33.334–33.334 |
| Low @ 30 | Transition | 4.051–4.328 | 0.391–0.480 | 50.000–50.000 |
| Auto | Globe | 9.829 | 1.194 | 16.667 |
| Auto | Star map | 4.408 | 0.911 | 16.667 |
| Auto | Transition | 13.008 | 0.755 | 16.667 |

Fixed High and Medium exceeded 8 ms on the globe and in transition in all three runs. Low @ 30 had a 50.000 ms transition display p99 in each run. Fixed Low @ 60 reached GPU p95 1.521–5.716 ms across these scenes. The table reports display p99. The live controller uses display p95 so an isolated long interval can appear in the table without triggering a quality change. The Auto run rendered 791 frames at High @ 60, 2,208 frames at Medium @ 60. Its recorded changes were High @ 60 → Medium @ 60 at GPU p95 12.019 ms and display p95 16.667 ms (0 consecutive headroom windows). Medium @ 60 → High @ 60 at GPU p95 4.299 ms and display p95 16.667 ms (30 consecutive headroom windows). High @ 60 → Medium @ 60 at GPU p95 12.851 ms and display p95 16.667 ms (0 consecutive headroom windows). [All observation windows and frames](measurements/m3-macos27-20261202/dynamic-quality/auto.json.gz)

Run `python3 scripts/measure-presentation.py foreground /path/to/NetGlobe.app /new/output --quality PROFILE` with a Release app containing the presentation benchmark. Supported profiles are `high`, `medium`, `low`, `low30` and `auto`. The default High command retains its strict 8 ms GPU, 2 ms draw and 16.7 ms display checks. Each profile validates the installed scene, actual render attachments, endpoint draw counts and frontmost-window state. `AdaptiveRenderQualityTests` exercises both downgrade signals, recovery hysteresis, cadence limits, power and manual choices. `RenderSnapshotTests.testRenderReferenceScenes` verifies all 11 existing references. [Native test results](measurements/m3-macos27-20261202/dynamic-quality/tests.txt)

## Native startup phases on Apple M3, 2 December 2026

The verified public 0.0.2 archive measured 2,890 / 2,043 / 3,398 ms from spawn to its reported presentation after three independent disk-cache purges. These samples identify the shipping baseline. The public binary predates phase tracing. [Archive digest, procedure and raw times](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/blob/b87ef49/docs/measurements/m3-macos27-20261202/public-0.0.2-cold-launch.json)

Separate native fixtures exercised startup paths that the demo does not normally need. A synthetic demo opened its bundled country MMDB on the engine worker in 4.826 ms. Creating an isolated local store took 3.019 ms to open SQLite, 10.699 ms to run the initial migration and 4.000 ms to read the time-zone table. Reopening that store with a saved city took 2.414 ms for SQLite and 1.717 ms for the city table. The existing schema skipped migration. The intervals nest inside engine creation or worker startup. The three fixture processes did not run the macOS window. [Raw interval pairs](measurements/m3-macos27-20261202/startup/rust-startup-fixtures.json)

Three cache-purged trials for each instrumented arm64 build used the same M3, logged-in account, bundled map, Universal Rust library and helper. Each build was installed separately in `/Applications`, and its ad-hoc signature was verified. Each run launched the app as the ordinary user. The observer recorded wall time immediately before spawn and used Metal's physical presentation timestamp for the endpoint. The final two trials of the progressive renderer and the last two three-trial series used one Standard Additions process per series to request `/usr/sbin/purge` before each individual spawn. Clocked intervals below are milliseconds. [Build and binary hashes](measurements/m3-macos27-20261202/startup/builds.json)

| Build | First displayed globe, three launches | Trials ≤1,500 ms |
| --- | --- | ---: |
| Instrumented rendering baseline | 2,968 / 1,949 / 1,935 | 0/3 |
| Async pipelines, empty globe and progressive UI | 1,987 / 1,811 / 1,901 | 0/3 |
| Above plus deferred system services | 2,604 / 1,451 / 1,556 | 1/3 |
| Integrated normal Release build with the synthetic measurement entry | 2,474 / 1,684 / 1,477 | 1/3 |

The public 0.0.2 marker waited for a nonzero engine sequence. On the instrumented baseline the first globe and that marker coincided in all three trials. The progressive renderer uses the production land mask and globe shader, presents it before the first data sequence, and then installs traffic and controls. The final build displayed its first data-bearing frame at 2,808 / 2,000 / 1,810 ms. [Baseline events](measurements/m3-macos27-20261202/startup/instrumented-baseline.json) · [Progressive rendering events](measurements/m3-macos27-20261202/startup/progressive-renderer.json) · [Deferred services](measurements/m3-macos27-20261202/startup/deferred-services.json) · [Integrated build events](measurements/m3-macos27-20261202/startup/integrated-release-entry.json)

| Final build phase | Trial 1 | Trial 2 | Trial 3 |
| --- | ---: | ---: | ---: |
| Spawn to Swift main | 1,219 | 504 | 374 |
| Swift main to globe view attached to its window | 909 | 900 | 821 |
| Attachment to first visible window | 222 | 152 | 160 |
| Visible window to first globe on screen | 125 | 128 | 122 |
| Workspace initialization (within the intervals above) | 8.7 | 13.9 | 17.0 |
| Metal device creation | 0.2 | 1.7 | 0.2 |
| Earth-mask PNG texture load | 72.3 | 51.9 | 29.9 |
| Empty-globe render pipeline | 10.0 | 8.9 | 11.7 |
| Traffic pipelines, asynchronous elapsed time | 102.5 | 37.4 | 46.1 |
| UI cities JSON read and decode | 1.2 | 1.0 | 0.9 |
| Native engine create / start | 0.9 / 0.04 | 6.6 / 0.13 | 7.4 / 0.05 |
| Country MMDB open on the native worker | 1.5 | 3.3 | 3.3 |

Only the first four rows partition total launch time. Later rows overlap with window creation, presentation or background work. The staged reader only opens SQLite, runs a migration or reads the timezone table when the selected source requires it. To collect candidate event pairs, run `python3 scripts/measure-launch-stages.py /Applications/NetGlobe.app --purge-cache --samples 3 --output launch.json` with an instrumented bundle. After publication, independently verify the new ZIP against its release SHA-256, install the extracted application, and repeat the public-package command in the acceptance checklist. [Native GPU and reference tests](measurements/m3-macos27-20261202/startup/renderer-tests.txt)

The same non-Debug integrated candidate then ran the synthetic Low @ 60 foreground command. All 722 submitted frames had GPU and actual presentation times. GPU p95 for globe, stars and transition was 3.590, 2.301 and 4.413 ms. This one-run smoke check verifies the command in the combined binary. The public-download repeat remains due after release. [Raw frames](measurements/m3-macos27-20261202/startup/integrated-low-foreground.json.gz) · [Summary](measurements/m3-macos27-20261202/startup/integrated-low-summary.json)

### Matched SwiftUI control and ten-launch distributions

On the same 8 GiB Apple M3 running macOS 27.2, source `ed5f36a` produced two Release-optimized Universal executables installed in `/Applications`. Both were stripped with `strip -D`, signed ad hoc and verified for arm64 and x86_64. The control reproduces the main Window, Settings, Diagnostics Window and MenuBarExtra. Its main window contains a single MTKView that clears a drawable. NetGlobe displays the production earth mask and globe shader. The launch arguments selected the synthetic demo, skipped onboarding and enabled the menu bar. Each endpoint comes from the first visible Metal drawable’s physical presentation timestamp. [Control source](../tools/launch-control/LaunchControl.swift) · [Observer and purge procedure](../scripts/compare-cold-launch.py)

Each of the ten pairs had its own purge before **each application**. The order alternated between control-first and NetGlobe-first. The ordinary-user timing process spawned each app immediately after the system confirmed the purge. Ten separate warm NetGlobe processes followed a single untimed-for-acceptance primer. The median averages the two middle samples and p90 is the ninth sorted sample. The first series overlapped a local test compilation during the first six launches. The complete series was excluded before starting the repeat. [Excluded preflight](measurements/m3-macos27-20261202/startup/paired-launch-preflight.json.gz) · [Acceptance series with executable hashes and every timestamp](measurements/m3-macos27-20261202/startup/paired-launch.json.gz)

| Application and cache state | n | Median (ms) | p90 (ms) | Maximum (ms) |
| --- | ---: | ---: | ---: | ---: |
| SwiftUI control, cold | 10 | 1,526.85 | 1,815.92 | 2,435.20 |
| NetGlobe, cold | 10 | 1,817.48 | 1,889.84 | 2,355.82 |
| NetGlobe, warm | 10 | 360.46 | 454.19 | 485.01 |

| Cold trial in each app’s launch order (ms) | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| SwiftUI control | 2,435.2 | 1,524.6 | 1,815.9 | 1,495.5 | 1,471.2 | 1,405.5 | 1,529.1 | 1,507.3 | 1,703.7 | 1,772.5 |
| NetGlobe | 1,839.0 | 1,635.3 | 1,837.0 | 2,355.8 | 1,874.8 | 1,798.0 | 1,889.8 | 1,734.8 | 1,770.3 | 1,698.2 |

| Independent cold phase medians (ms) | SwiftUI control | NetGlobe |
| --- | ---: | ---: |
| Spawn to Swift main | 426.32 | 544.66 |
| Swift main to view attached to window | 970.23 | 985.47 |
| Attached to visible window | 50.78 | 171.87 |
| Visible window to displayed drawable | 94.32 | 93.35 |

NetGlobe’s cold median exceeded the control by **290.63 ms**. The minimal control itself spent a median 970 ms between Swift main and attaching its view. The matched scenes support the decision to accept shared system and framework startup cost under the 300 ms allowance. NetGlobe reached the absolute 1,500 ms target in 0/10 cold trials. The public release still requires its own ten-launch verification. [Acceptance conditions](decisions.md#2026-12-02--conditional-acceptance-of-the-m3-cold-launch-deviation)

The presented-handler callback starts the workspace immediately on the main actor. Across the ten cold NetGlobe processes the measured interval from displayed globe to workspace start was 0.51–1.17 ms (median 0.68 ms). The first data-bearing frame appeared a median 357.71 ms after workspace start and 2,145.29 ms after spawn. A hidden or menu-bar-only session has a two-second application-level fallback after launch. The first drawable, a Metal failure or a non-rendering tab can start the engine earlier. Shutdown cancels the fallback. [Raw workspace and first-data signposts](measurements/m3-macos27-20261202/startup/paired-launch.json.gz)

The stripped Universal NetGlobe executable measured 14,394,752 bytes, and the two-architecture Rust static archive used at link time measured 80,367,992 bytes. The Rust FFI inherits ThinLTO and one codegen unit. Both the public 0.0.2 archive and this candidate stripped their main executables. Their final link commands omit `-dead_strip`. Archive size alone does not measure how much Rust code the linker included in either executable. [Per-architecture sizes, flags and public archive job](measurements/m3-macos27-20261202/startup/link-audit.json.gz)

The M3 passed 14 native tests in `PresentationProbeTests`, `RenderSnapshotTests` and `AdaptiveRenderQualityTests`. These cover inline startup, cancellation and timeout, the 11 committed image references and the bloom texture readback. [Individual XCTest results](measurements/m3-macos27-20261202/startup/paired-launch-tests.json.gz)

To repeat, build the control with `bash tools/launch-control/build.sh`. Install the signed Universal candidate and control in `/Applications`, then run the following from a logged-in desktop. Keep local builds and tests idle until the observer finishes.

```sh
python3 scripts/compare-cold-launch.py /Applications/NetGlobe-Startup-R6.app \
  launch-comparison.json.gz --control /Applications/NetGlobe-StartupControl-R6.app --samples 10
```

## Screen-space route detail on Apple M3, 2 December 2026

Three independent foreground launches measured source `1685661` on an 8 GiB M3 running macOS 27.2. Every frame contained the 100,000-flow workload. Every completed draw reported 5,000 globe routes, 3,000 star links, four scene samples, two bloom layers, enabled labels and a configured 64-segment curve. The normal app window presented all 716, 721 and 718 submitted frames respectively at 1600 × 1000 on the 60 Hz display. Low Power Mode was off and the reported thermal state was nominal throughout.

| Scene | GPU p95 in runs 1 / 2 / 3 (ms) | Main-thread draw p95 range (ms) | Display interval p99 range (ms, rounded) |
| --- | --- | --- | --- |
| Globe | 7.315 / 8.864 / 8.975 | 1.095–1.212 | 16.667–16.667 |
| Star map | 3.218 / 4.286 / 3.473 | 0.903–0.941 | 16.667–16.667 |
| Transition | 12.112 / 11.295 / 10.877 | 0.785–0.936 | 16.667–16.667 |

All three star-map GPU measurements and all nine draw and display measurements met their budgets. Globe exceeded 8 ms in two runs and transition exceeded it in all three. The full rendering hashes were matched to the frozen source used to build the measured app. [Per-frame traces, build hashes and per-run percentiles](measurements/m3-macos27-20261202/adaptive-strips/summary.json)

`RenderSnapshotTests.testRenderReferenceScenes` passed all 11 committed references with the existing two-channel-level outlier boundary, 0.5% outlier limit and 0.5 mean error limit. In the 5,000-route globe scene 3,249 of 1,600,000 pixels exceeded two channel levels, with mean absolute error 0.04830. `AdaptiveGlobeStripTests.testIndirectStripKeepsAllRoutesAndReversesEntirePainterOrder` verified both drawing orders across a 64-route workgroup boundary. The separate 231-scene forward-renderer comparison now reports historical differences. [Reference-image errors and reference hashes](measurements/m3-macos27-20261202/adaptive-strips/fixed-images.json) · [Native test results](measurements/m3-macos27-20261202/adaptive-strips/tests.txt)

## Star-label preparation on Apple M3, 1 December 2026

Commit `ff0150d` lets the background scene builder rasterize prospective star labels before the first draw of a new traffic update. The main thread retains placement and uploads the labels it actually displays. Each update can prepare up to 24 names and 512 KiB of bitmaps. [Source hashes and signed application identity](measurements/m3-macos27-20261201/star-labels-ff0150d/summary.json)

Three consecutive 60 Hz foreground runs on the Apple M3 used 100,000 flows, 5,000 globe routes and 3,000 star links at 1600×1000. Every completed frame reported High quality, four scene samples, 64 arc segments, two bloom levels and enabled labels. All 2,167 draws completed on the GPU and presented. Each of the three star-map draw p95s was below the 1.45 ms historical maximum. All modes met the 2 ms draw and 16.7 ms display limits. The globe and transition exceeded the 8 ms GPU budget in every run. [First run, 724 frames](measurements/m3-macos27-20261201/star-labels-ff0150d/run-1.json.gz) · [Second run, 722 frames](measurements/m3-macos27-20261201/star-labels-ff0150d/run-2.json.gz) · [Third run, 721 frames](measurements/m3-macos27-20261201/star-labels-ff0150d/run-3.json.gz)

| Scene | GPU p95 range | Main-thread draw p95 range | Display interval p99 range |
| --- | ---: | ---: | ---: |
| Globe | 10.461–10.809 ms | 1.050–1.240 ms | 16.66696–16.66700 ms |
| Star map | 4.372–4.626 ms | 0.877–0.922 ms | 16.66700–16.66712 ms |
| Transition | 12.130–12.731 ms | 0.645–0.840 ms | 16.66696–16.66712 ms |

A separate offscreen experiment alternated preparation off, on, on, off in a single native executable. Each run used the same 95 traffic updates after its initial scene. Across 1,140 draws, preparation reduced the first draw after an update from 1.624 to 0.888 ms p95. Repeated draw p95 changed from 0.659 to 0.681 ms. The p95 delay between submitting a new sequence and installing it increased from 8.043 to 9.628 ms. The worker supplied 1,348 of 1,380 newly uploaded label bitmaps. [Raw samples, build manifest and reproduction scripts](measurements/m3-macos27-20261201/star-labels-ff0150d/offscreen-abba.tar.gz)

`testPreparedStarLabelMatchesSynchronousRenderingAndRejectsOtherScales` compared the asynchronously prepared and synchronously drawn text pixel for pixel at 2× and 1×. All six rendering tests passed, including the 11 stored reference images. All 231 comparisons with the original forward renderer passed. The largest outlier fraction was 0.3085%, and the largest mean channel error was 0.086235 or less on the 0–255 scale. [Six native test results](measurements/m3-macos27-20261201/star-labels-ff0150d/tests.txt) · [Per-case image errors](measurements/m3-macos27-20261201/star-labels-ff0150d/image-errors.json.gz)

## Dense globe routes and two-layer bloom on Apple M3, 1 December 2026

Commit `9ec14e8` samples a color table for dense globe strokes at the globe endpoint. For eligible opaque styles it estimates the color behind saturated samples. The High profile retains four scene samples, both HDR bloom layers and label rendering. The bloom pass thresholds the original sampling positions before downsampling to quarter and eighth resolution. Filter radii account for the new pixel sizes. [Renderer source and signed build fingerprints](measurements/m3-macos27-20261201/foreground-9ec14e8/summary.json)

Three consecutive foreground runs drew 100,000 active flows and 5,000 globe routes on a 1600×1000 drawable at 60 Hz. All 2,159 submitted frames produced both GPU completion and display timestamps. The 2 ms draw and 16.7 ms presentation limits passed in each scene. The globe and transition exceeded 8 ms GPU p95 in every run. [First run, 718 frames](measurements/m3-macos27-20261201/foreground-9ec14e8/run-1.json.gz) · [Second run, 718 frames](measurements/m3-macos27-20261201/foreground-9ec14e8/run-2.json.gz) · [Third run, 723 frames](measurements/m3-macos27-20261201/foreground-9ec14e8/run-3.json.gz)

| Scene | GPU p95 range | Main-thread draw p95 range | Display interval p99 range |
| --- | ---: | ---: | ---: |
| Globe | 8.519–10.671 ms | 1.199–1.262 ms | 16.66704–16.66725 ms |
| Star map | 3.478–4.461 ms | 1.418–1.556 ms | 16.66704–16.66721 ms |
| Transition | 10.115–12.675 ms | 0.739–0.790 ms | 16.66700–16.66725 ms |

Star-map draw p95 exceeded the previous three-run maximum of 1.45 ms twice. A separate interleaved comparison ran the earlier signed app, the candidate twice, then the earlier app again. The candidate recorded 1.305 and 1.352 ms on the star-map main thread, and both controls were above 1.42 ms. Transition GPU p95 varied substantially across these four runs. All four recordings had complete presentation timestamps. [First control](measurements/m3-macos27-20261201/foreground-9ec14e8/pair-1-baseline.json.gz) · [First candidate](measurements/m3-macos27-20261201/foreground-9ec14e8/pair-2-candidate.json.gz) · [Second candidate](measurements/m3-macos27-20261201/foreground-9ec14e8/pair-3-candidate.json.gz) · [Final control](measurements/m3-macos27-20261201/foreground-9ec14e8/pair-4-baseline.json.gz)

| Run order | Globe GPU p95 | Star map GPU p95 | Transition GPU p95 |
| --- | ---: | ---: | ---: |
| Control | 11.874 ms | 5.605 ms | 14.075 ms |
| Candidate | 10.462 ms | 5.247 ms | 13.615 ms |
| Candidate | 10.378 ms | 3.846 ms | 10.038 ms |
| Control | 12.169 ms | 5.738 ms | 13.806 ms |

`RenderSnapshotTests.testRenderReferenceScenes` passed all 11 checked-in reference images. `testDenseGlobeMaterialTablePreservesStrokeOrderUpTo256Rows` verified compact stroke order, direction flags and fallback at 257 materials. All 231 scenes in `RenderImageAudit` passed against the original 4× forward renderer. The largest outlier fraction was 0.3085% and the largest mean absolute channel difference was 0.086235 or less. The raw comparison records the checkout parent before the source commit. The per-file hashes match the committed renderer and the foreground build. [Per-case results](measurements/m3-macos27-20261201/foreground-9ec14e8/image-errors.json.gz)

The hosted macOS 26.7.2 comparison also passed 231/231 on a paravirtualized GPU. Each renderer source hash matched the M3 build. Its largest outlier fraction was 0.288375% and its largest mean absolute channel difference was 0.07400125. [Hosted comparison job](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46615667549/job/142531975628) · [Hosted per-case data](measurements/macos26-46615667549/image-errors.json.gz)

In `9d48d04`, High uses the original bloom grids whenever halving would omit a source row or column. At 1600×1000 both source grids halve exactly and use the same filters as the timed build. `testHighBloomPreservesCenterLineWhileResizing` exercised seven consecutive drawable sizes on M3, including 1606×1000 and 1×1. The five rendering tests passed, as did all 231 comparisons with the original forward renderer. The foreground timings above were collected on `9ec14e8`. [Rendering tests](measurements/m3-macos27-20261201/bloom-resize-9d48d04/tests.txt) · [Per-case image data](measurements/m3-macos27-20261201/bloom-resize-9d48d04/image-errors.json.gz)

## Dense-route material trial on Apple M3, 1 December 2026

A local candidate cached premultiplied stroke colors in a texture for the stationary globe and estimated the remaining color behind samples that reached the dense globe route layer limit. It used the same 1600×1000 High configuration, 4× MSAA, two bloom levels, labels, 100,000 flows and 5,000 globe routes. All 2,171 submitted draws completed and presented in three foreground runs. Each completed draw reported the High workload. The app verified window focus at every workload update. The globe and transition still exceed the 8 ms GPU budget. [Build fingerprints and individual run summaries](measurements/m3-macos27-20261201/foreground-material-trial/summary.json) · [Exact candidate patch against `39e6e2a`, gzip](measurements/m3-macos27-20261201/foreground-material-trial/candidate.patch.gz)

| Scene | GPU p95 range | Main draw p95 range | Presented interval p99 range |
| --- | ---: | ---: | ---: |
| Globe | 9.894–10.201 ms | 1.075–1.313 ms | 16.66721 ms |
| Star map | 3.736–4.878 ms | 1.251–1.335 ms | 16.66700–16.66717 ms |
| Transition | 11.534–12.294 ms | 0.745–0.871 ms | 16.66700–16.66729 ms |

`RenderSnapshotTests.testRenderReferenceScenes` passed the 11 checked-in references. `RenderImageAudit` passed all 231 comparisons against the original forward renderer. The largest fraction of pixels exceeding two channel levels was 0.0415625%. The largest mean absolute channel difference was 0.050637. [Individual image errors, gzip](measurements/m3-macos27-20261201/foreground-material-trial/image-errors.json.gz) · [724 foreground samples, gzip](measurements/m3-macos27-20261201/foreground-material-trial/run-1.json.gz) · [723 foreground samples, gzip](measurements/m3-macos27-20261201/foreground-material-trial/run-2.json.gz) · [724 foreground samples, gzip](measurements/m3-macos27-20261201/foreground-material-trial/run-3.json.gz)

## Foreground presentation on Apple M3, 1 December 2026

Commit `3f8a67f` assigns stable curve slots to places as their traffic rankings change. An independently rebuilt app ran the 100,000-flow stress workload on the M3 at 60 Hz with a 1600×1000 drawable. Each of 720 completed GPU draws recorded a four-sample scene texture, two bloom layers, enabled labels, 5,000 installed globe routes and 3,000 installed star links. Every draw produced a system presentation timestamp. The window remained active, visible and frontmost for all 113 updates. Low Power Mode was off and the thermal state was nominal. [Raw frames](measurements/m3-macos27-20261201/foreground-3f8a67f/samples.json) · [Workload and percentiles](measurements/m3-macos27-20261201/foreground-3f8a67f/summary.json) · [Source and signed binary hashes](measurements/m3-macos27-20261201/foreground-3f8a67f/build.json)

| Scene | Frames | Main draw p95 | GPU p95 | Presented interval p99 |
|---|---:|---:|---:|---:|
| Globe | 229 | 1.19 ms | 11.16 ms | 16.66704 ms |
| Star map | 349 | 1.44 ms | 4.96 ms | 16.66712 ms |
| Transition | 142 | 0.74 ms | 11.90 ms | 16.66704 ms |

Two additional foreground runs of the same signed app presented every submitted frame (717/717 and 716/716). Globe GPU p95 was 11.16 and 11.08 ms. Transition GPU p95 was 12.43 and 11.49 ms. The slowest scene in either run had a main-thread p95 of 1.45 ms and an interval p99 of 16.66734 ms or less. Each repeated run used the same per-draw High checks. [Repeat summaries](measurements/m3-macos27-20261201/foreground-3f8a67f/repeats.json) · [First raw recording, gzip](measurements/m3-macos27-20261201/foreground-3f8a67f/repeat-a.json.gz) · [Second raw recording, gzip](measurements/m3-macos27-20261201/foreground-3f8a67f/repeat-b.json.gz)

The public renderer passed 231 image comparisons against the original native 4× forward renderer using the Rust stress scene. The comparisons covered animation time, traffic direction, globe and star zoom, rotation, and both transition directions. At most 0.034625% of pixels differed by more than two channel levels, within the 0.5% limit. [Per-image differences](measurements/m3-macos27-20261201/foreground-3f8a67f/image-errors.json)

The reproducible comparison builds the forward renderer and its earth texture from `bcec25d` alongside the candidate. On the M3, all 231 comparisons at `1d62921` passed. The largest mean absolute channel difference was 0.050637 on the 0–255 scale. Each case records both error metrics, and the report includes the source hashes and camera settings. The native snapshots workflow runs the same comparison and uploads `cases.json`. [M3 comparison report](measurements/m3-macos27-20261201/foreground-3f8a67f/forward-comparison.json)

All three scenes met the 2 ms main-thread and 16.7 ms presentation budgets. The globe and transition exceeded the 8 ms GPU budget. The previous 724-frame run on `27d85cb` measured GPU p95 at 11.28 ms for the globe, 3.68 ms for the star map and 11.38 ms for transitions. [Previous frames](measurements/m3-macos27-20261201/foreground-27d85cb/samples.json) · [Previous percentiles](measurements/m3-macos27-20261201/foreground-27d85cb/summary.json) · [Previous build](measurements/m3-macos27-20261201/foreground-27d85cb/build.json)

A Release-optimized AppKit window ran the production Metal surface and Rust engine for 12 seconds. High quality used 4× MSAA, both bloom layers and labels on a 1600×1000 drawable at 60 Hz. All 114 workload updates reported 100,000 flows, 5,000 routes and an active, visible, key window belonging to the frontmost process. All 723 submitted frames produced a GPU completion and a drawable presentation timestamp. This experiment used the scalar glyph-outline filter. [Raw timestamps](measurements/m3-macos27-20261201/foreground-stencil/samples.json) · [Distributions and foreground checks](measurements/m3-macos27-20261201/foreground-stencil/summary.json) · [Source and binary hashes](measurements/m3-macos27-20261201/foreground-stencil/inputs.json)

| Scene | Frames | Main draw p95 | GPU p95 | Presented interval p99 |
|---|---:|---:|---:|---:|
| Globe | 230 | 1.51 ms | 11.19 ms | 16.66704 ms |
| Star map | 350 | 3.31 ms | 4.85 ms | 16.66700 ms |
| Transition | 143 | 0.92 ms | 12.27 ms | 16.66712 ms |

The frame interval passed in all three scenes. Globe and transition GPU time and star-map main-thread draw time exceeded their budgets. The draw timer sums work on the main thread across drawable request and delivery. The interval uses consecutive system-reported presentation timestamps. In this recording, `acquisitionMs` covers main-thread request overhead. The independent image comparison against the original 4× renderer also covered dense transitions at blend 0.25 and 0.75 and the dense star map. Their outlier fractions were 0.0012%, 0.1459% and 0.1473% against the existing 0.5% limit. [Per-image measurements](measurements/m3-macos27-20261201/foreground-stencil/dense-image-errors.json)

## Resident engine and CPU frame publication on Apple M3, 1 December 2026

The engine groups 64 adjacent flows for maintenance. A group whose rates have decayed to zero sleeps until its earliest timeout or parser deadline. A packet or swap removal wakes the affected group. A DNS update rescans the flow table. Rule evaluation and ordered one-second totals keep their existing schedule. The frame publisher reads the current counters and adds traffic in the original order. A bounded per-flow hint can reuse routing and display metadata while the row revision and search are unchanged. Historical windows cache a compact active-count index and validate it after route removal.

Rust 1.94.0 compared baseline `b559113b24109a2b1a6ebf90f99c0ae400f1e4ed` with candidate `da259d9399ecbd93fa509eba12d05d2e00f308a5` on a Mac15,12 with 8 GiB of memory, running macOS 27.2 (26B123) on battery. The table lists the four fresh processes in execution order. Tick times describe 720 individual advances per process. Live and 5-minute frame figures are nearest-rank medians of ten Criterion sample means. [Source fingerprints, binaries, swap counters and raw timings](measurements/m3-macos27-20261201/cpu-comparison.json)

| Build | Tick p50 | Tick p95 | Tick p99 | Live frame p50 | 5-minute frame p50 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Baseline | 2.21 ms | 2.63 ms | 2.93 ms | 8.15 ms | 7.93 ms |
| Candidate | 0.75 ms | 3.52 ms | 5.29 ms | 5.74 ms | 7.76 ms |
| Candidate | 0.41 ms | 2.14 ms | 2.39 ms | 5.73 ms | 7.90 ms |
| Baseline | 2.28 ms | 2.83 ms | 3.36 ms | 8.16 ms | 7.96 ms |

The candidate reduced median resident tick time in both runs and live frame publication time by about 30%. Changes to the 5-minute frame median were small. All four tick p99 measurements were under 10 ms. The first candidate run had a higher p99 than either baseline and saw about 50 MiB of system-wide swap-in during the tick workload. In a separate candidate run the engine ingested 1,024 synthetic UDP records in 0.565 ms at p50, about 1.81 million records/s against the 200,000 records/s ingestion target. [Ingestion sample data](measurements/m3-macos27-20261201/ingest.json)

### Physical display on the development Mac

A Release-optimized XCTest built with Xcode 16.2 drove `stress-5k` at High quality with labels and bloom on an Apple M3. The 1600×1000 drawable was on a 2940×1912 display reporting 60 Hz. Thermal state was nominal and Low Power Mode was off. All 691 submitted draws produced both a GPU execution time and a presentation timestamp. The table uses nearest-rank percentiles. [Raw draws and display timestamps](measurements/m3-macos27-20261201/display-samples.json) · [Percentiles and configuration](measurements/m3-macos27-20261201/display-summary.json)

| Mode | Presented draws | Main draw p95 | GPU p95 | Display interval p99 |
| --- | ---: | ---: | ---: | ---: |
| Globe | 220 | 9.45 ms | 16.33 ms | 33.33 ms |
| Stars | 337 | 9.13 ms | 12.59 ms | 33.33 ms |
| Transitions | 134 | 9.06 ms | 20.93 ms | 33.33 ms |

Each mode exceeded the 2 ms draw, 8 ms GPU and 16.7 ms display-interval targets. Across 104 distinct synthetic engine sequences observed on screen, the p95 from engine frame production to the first corresponding drawable presentation was 177.77 ms. Measuring a live packet through first display still requires a timestamp correlated with that specific packet on the capture path. These figures cover one development Mac and one run.

### Launch of the public 0.0.2 app

The exact ad-hoc Universal ZIP (SHA-256 `ddaf306ccc56aea297f55a180db9b8bc666e8f695f451bdb2cffcfda38032b6b`) was extracted into the project build directory. Each native arm64 process opened the normal demo with onboarding marked complete for that process and no capture authorization. Process spawn to the first presented scene took **2,937 ms, 800 ms and 689 ms** in order. The first exceeded 1.5 s. The filesystem cache was uncontrolled, and the reference-machine cold launch from Applications remains open. [Launch samples and archive identity](measurements/m3-macos27-20261201/launch.json)

## Reproduce the synthetic measurements

Use two checkouts and the same Rust toolchain. Run the builds before timing, then compare the binaries on an otherwise quiet Mac.

```sh
python3 scripts/measure-cpu.py build /path/to/baseline build/perf/baseline
python3 scripts/measure-cpu.py build /path/to/candidate build/perf/candidate
python3 scripts/measure-cpu.py compare build/perf/baseline build/perf/candidate build/perf/comparison.json
```

The comparison runs baseline, candidate, candidate, baseline. Each fresh process maintains 100,000 UDP flows for 720 individually timed calls to `advance`. Each call follows 1,000 rotating packet updates. The frame benchmarks use the actual publisher and update 5,000 of 100,000 resident flows between timed publications. For each Criterion workload the JSON records the iteration count and elapsed nanoseconds for each sample. Divide elapsed time by iterations for a sample mean. The report also records source and binary hashes and system-wide swap-in counters.

To reproduce the 231 image comparisons, use a Metal-capable Mac and a checkout containing commit `bcec25d`. The script uses one synthetic stress frame for both renderers and writes a new JSON report. Its exit status checks the case count and both image thresholds.

```sh
make xcframework
python3 scripts/compare-render-images.py build/perf/image-errors.json
```

### Measure a public Universal Release

Use the published tag that includes the presentation benchmark and the measurement script from that tag. The 0.0.2 binary predates the entry point. Download its successor’s Universal app archive and checksum manifest into a fresh directory. These commands check the archive digest, extract the signed app and run its explicit synthetic benchmark on the unlocked display. Set `version` to the tag being validated.

```sh
results=$(mktemp -d)
asset="NetGlobe-$version-macOS-universal.zip"
gh release download "$version" --repo FLAMINGOFF/Real-time-Network-Traffic-Visualization \
  --pattern "$asset" --pattern SHA256SUMS.txt --dir "$results"
(cd "$results" && awk -v file="$asset" '$2 == file { print; found++ } END { if (found != 1) exit 1 }' \
  SHA256SUMS.txt > app.sha256 && shasum -a 256 -c app.sha256)
ditto -x -k "$results/$asset" "$results/unpacked"
codesign --verify --strict --deep --all-architectures "$results/unpacked/NetGlobe.app"
python3 scripts/measure-presentation.py foreground "$results/unpacked/NetGlobe.app" \
  "$results/foreground" --quality high
```

The script launches the shipped executable with `--measure-presentation` as its sole argument. This opens a standard 1600 × 1000 benchmark window and runs the built-in synthetic stress source in a private temporary directory. The report contains timing, synthetic sequence numbers, render settings and counts. The normal application opens through its usual entry point. Keep the benchmark window frontmost for the full run. The results directory retains `samples.json`, `summary.json` and the app log even when the High budget check returns failure. A release validation should record the tag and verified archive SHA-256 next to those results.

A local Universal Release built with optimization and with both DEBUG and testability disabled verified the entry point after ad-hoc signing and ZIP extraction. All 725 draws returned GPU times and 721 returned presentation timestamps. The star-map draws numbered 287–290 lacked display timestamps. The strict checker reported these four missing presentations and the High GPU overruns on globe and transition. The packaged smoke produced timings for all three scenes. Post-publication acceptance uses the separately downloaded, verified tag. [Raw frames](measurements/m3-macos27-20261202/release-presentation-entry/release-smoke.json.gz) · [Build, hashes and per-scene sample counts](measurements/m3-macos27-20261202/release-presentation-entry/summary.json)

For a local build, `make CONFIGURATION=Release app` produces the application with the same entry point. The `display` test-host measurement below uses a testable build.

The foreground command verifies app activation, key-window status, the system’s frontmost process and 100,000 active flows with 5,000 routes. It switches from globe to stars at 2.5 seconds and back at 9.5 seconds. It writes the raw samples and summary to a new results directory, then checks all three budgets per scene. Main draw time includes work on the UI thread before and after the drawable request. The separate acquisition measurement covers the elapsed wait through delivery. Actual presentation intervals include missed refreshes. Synthetic frame age starts when the engine produces the frame. The XCTest entry point uses the same workload and sample collector.

```sh
python3 scripts/measure-presentation.py display
python3 scripts/measure-presentation.py summarize build/presented-stress.json
python3 scripts/measure-presentation.py launch /path/to/NetGlobe.app --samples 3
```

The launch command starts a fresh app process in normal demo mode and measures from immediately before spawn through the first presented scene. It leaves the filesystem cache uncontrolled. The public cold-launch target applies to the installed ad-hoc Release app before any capture authorization. An authorized live capture-to-display run measures the separate packet timestamp to presentation interval.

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
