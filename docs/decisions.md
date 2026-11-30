# Design decisions

## 2026-11-30 · M0 build boundary

The bootstrap app reads the two version functions defined by the C ABI. The first local build is `0.0.1+0` with ABI 1. Rust workspace crates describe the internal dependency graph. Each later milestone introduces its external runtime dependencies when its code first uses them. This keeps the initial build small and makes each new dependency visible in review.

M0 runs without installing privileged services. The capture source, helper registration and renderer arrive in their respective milestones.
