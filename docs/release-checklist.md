# Release acceptance

Record the source commit, archive SHA-256, runner or Mac model, architecture, macOS version and Xcode version with every result. Tick a gate only against the candidate being released. The shipping version and the build number must identify both the app and helper.

## Source and CI

The [bootstrap run](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46389976687) built and launched the initial app. The [integration run](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46398399934) includes separate results for live network capture, Rust, Swift and lint. The [native curl recording](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46398391258) produced a sanitized 24-record arm64 PKTAP fixture on macOS 26.7.2. Its source-grounded metadata and hash are checked into `fixtures/pcap`.

- [ ] Build a clean checkout with `make bootstrap && make lint && make test && make app`. Run the helper harness, fuzz smoke and `make e2e-capture` on the configured runners. Retain failing logs and Xcode result bundles.
- [ ] Replay the synthetic fixture and the anonymized reference captures. Check process ground truth, naming, bytes and latency. Verify the privacy review and source/license for every distributed fixture.
- [ ] Capture native rendering references and review the globe, star map, transition, accessibility and stress scenes on the reference configuration. Verify subsequent pixel comparisons against the reviewed baseline.
- [ ] Record three consecutive passing nightly runs including fuzzing, sanitizers, benchmark changes and advisories.

## Signed candidate

Initialize the public `FLAMINGOFF/homebrew-tap` repository with the README and the hidden `.github/workflows/tests.yml` from `packaging/homebrew/tap/`. The release workflow renders both Ruby package definitions from `packaging/homebrew/*.rb.tmpl` using verified distribution hashes.

- [ ] Configure the signing environment with a Developer ID Application identity, its matching Team ID and the App Store Connect notary credentials. Keep signing secrets outside source control.
- [ ] Set the three-part version in Cargo and Xcode with `scripts/bump-version.sh`. Review the changelog and merge the version change into main.
- [ ] Run the release workflow manually on main with dry run enabled. Download the candidate and verify both supplied hashes. Confirm the local third-party notices and DB-IP attribution.
- [ ] Run `scripts/sign.sh --verify /path/to/NetGlobe.app` with the expected `NG_TEAM_ID`. Require a Universal main executable and helper, hardened runtime and a valid launch daemon manifest.
- [ ] Validate app and DMG with `xcrun stapler validate`. Confirm Gatekeeper assesses the DMG for opening and the extracted app for execution as a notarized Developer ID build.

## System and hardware

- [ ] On clean user accounts on macOS 14, 15, 26 and available newer supported systems, copy the app to Applications, launch offline and use demo before installing the helper.
- [ ] Register the service, approve it in System Settings and run local capture. Test simultaneous clients, sleep/wake, interface changes, helper repair and a version upgrade. Record whether the OS prompts again.
- [ ] Verify retention, hostname controls, list import, interrupted DB downloads, clear-data confirmation, JSON/CSV exports and the removal of saved credentials. Confirm that the production helper rejects an unsigned client.
- [ ] Run the measurements in [the performance plan](perf.md) on the reference Mac. Attach model, power state, raw traces and counters for the same candidate.
- [ ] Install the release candidate and CLI through the tap. Run Homebrew style, audit and installation tests on the tap. Remove the helper before uninstall and verify cleanup with a new login.

## Publication

- [ ] After candidate acceptance push an annotated version tag pointing at the approved main commit. The release environment owner reviews and approves publication.
- [ ] Verify the GitHub Release contains the stapled DMG, source tarball and both checksums. Confirm that the published tap references the exact version and SHA-256 of each asset.
