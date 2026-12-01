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
