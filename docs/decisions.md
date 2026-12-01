# Design decisions

## 2026-11-30 · M0 build boundary

The bootstrap app reads the two version functions defined by the C ABI. The first local build is `0.0.1+0` with ABI 1. Rust workspace crates describe the internal dependency graph. Each later milestone introduces its external runtime dependencies when its code first uses them. This keeps the initial build small and makes each new dependency visible in review.

M0 runs without installing privileged services. The capture source, helper registration and renderer arrive in their respective milestones.

## 2026-11-30 · Integrated development branch

The owner requested the full implementation in the same repository. Work after bootstrap uses the `v1-source` pull request so capture, protocol, rendering and the app can be tested together against the same revision. The source version stays at its development value until a candidate passes the release checklist.

The project keeps three kinds of replay evidence. Generated packets give complete control over delegation, QUIC, ECH, VPN, proxies, fragments, NAT and alert conditions. The hosted Mac fixture records a single instrumented loopback connection and verifies the client PID and both endpoints before sanitization. Reference-machine and user-application recordings have separate acceptance requirements. Dataset provenance and reproduction commands are in [the fixture register](../fixtures/SOURCES.md).

## 2026-12-01 · Public distribution and capture (§18.10, §18.11, §19)

GitHub Releases is the distribution channel. Each public tag identifies one source revision, a Universal macOS app, a Universal CLI and a SHA-256 manifest. The distributed executables use ad hoc signatures. Building and publishing them requires neither an Apple Developer Program account nor a Homebrew tap. The release workflow and checklist implement this decision for subsequent tags. [Public 0.0.1 artifacts](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/releases/tag/0.0.1) · [Release checklist](release-checklist.md)

For live capture with the public app, the user authorizes the system capture command for one session. NetGlobe reads the packet stream as the logged-in user. The separately signed daemon retains its existing peer identity requirements for deployments that use it. The original 0.0.1 GUI supports demo and replay, and its CLI supports live capture. [Capture protocol](protocol.md)

The integrated branch history predates the milestone-by-milestone review process. The verification register links each requirement to executable checks or recorded measurements and lists outstanding manual evidence. Maintainers can reproduce any historical source tree using its Git tag or commit. [Verification register](verification.zh-CN.md) · [Fixture provenance](../fixtures/SOURCES.md)

## 2026-12-02 · M3 GPU budget for dense traffic

At the previous review, three foreground runs put globe GPU p95 at 10.461–10.809 ms and transition at 12.130–12.731 ms. Earlier experiments covered compact material uploads and reduced-resolution bloom. A single-sample analytic coverage trial produced 18.857% outlier pixels in the stored dense-globe view against its 0.5% limit. This round kept four-sample coverage and compacted projected ribbons where both edges stay within 0.40 physical pixels. The conservative path retains full detail near the globe silhouette and when the camera leaves its home position or default zoom. Dynamic projection and compositing during transitions still consume part of the frame budget. Individual stage times for these foreground runs were not measured.

The three new GPU p95 ranges were 7.315–8.975 ms for globe, 3.218–4.286 ms for stars and 10.877–12.112 ms for transition. Draw p95 and display p99 met their targets in every run. The 8 ms GPU requirement remains open. Optimization stops at this review point. Frank will decide whether to accept the measured deviation for release. The 11 committed image references remain the required visual check, and the original 231-scene comparison provides diagnostic data. [Foreground data and visual comparisons](perf.md#screen-space-route-detail-on-apple-m3-2-december-2026)
