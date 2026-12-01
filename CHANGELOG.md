# Changelog

This project follows Keep a Changelog and uses Semantic Versioning.

## [Unreleased]

## [0.0.2] - 2026-12-01

- Enable a session-authorized live capture path in the macOS app.
- Build ad hoc Universal app and CLI archives for GitHub Releases and publish SHA-256 checksums.
- Skip unnecessary maintenance on idle connections and reuse frame routing metadata as traffic counters change. See [performance measurements](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/blob/0.0.2/docs/perf.md) for workloads, results and outstanding reference-machine checks.
- Limit self-signing noise to the verified local monitor components and expand passive protocol coverage.

## [0.0.1](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/releases/tag/0.0.1)

### Added

- A SwiftUI workspace with globe and star-map views, process and connection inspection, alerts, local pcap replay and synthetic traffic.
- A Rust engine and CLI for passive flow analysis, protocol metadata, GeoIP lookup, traffic summaries and local history.
- A macOS capture service, authenticated IPC, deterministic fixtures, a frame-based C ABI and developer build and packaging scripts.
