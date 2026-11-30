# Design decisions

## 2026-11-30 · M0 build boundary

The bootstrap app reads the two version functions defined by the C ABI. The first local build is `0.0.1+0` with ABI 1. Rust workspace crates describe the internal dependency graph. Each later milestone introduces its external runtime dependencies when its code first uses them. This keeps the initial build small and makes each new dependency visible in review.

M0 runs without installing privileged services. The capture source, helper registration and renderer arrive in their respective milestones.

## 2026-11-30 · Integrated development branch

The owner requested the full implementation in the same repository. Work after bootstrap uses the `v1-source` pull request so capture, protocol, rendering and the app can be tested together against the same revision. The source version stays at its development value until a candidate passes the release checklist.

The project keeps three kinds of replay evidence. Generated packets give complete control over delegation, QUIC, ECH, VPN, proxies, fragments, NAT and alert conditions. The hosted Mac fixture records a single instrumented loopback connection and verifies the client PID and both endpoints before sanitization. Reference-machine and user-application recordings have separate acceptance requirements. Dataset provenance and reproduction commands are in [the fixture register](../fixtures/SOURCES.md).
