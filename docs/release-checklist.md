# Release acceptance

Record the source commit, archive SHA-256, runner or Mac model, architecture, macOS version and Xcode version with every result. Tick a gate only against the candidate being released. The shipping version and the build number must identify both the app and helper.

## Source and CI

The [bootstrap run](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46389976687) built and launched the initial app. The [integration run](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46398399934) includes separate results for live network capture, Rust, Swift and lint. The [native curl recording](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46398391258) produced a sanitized 24-record arm64 PKTAP fixture on macOS 26.7.2. Its source-grounded metadata and hash are checked into `fixtures/pcap`.

- [ ] Build a clean checkout with `make bootstrap && make lint && make test && make app`. Run the helper harness, fuzz smoke and `make e2e-capture` on the configured runners. Retain failing logs and Xcode result bundles.
- [ ] Replay the synthetic fixture and the anonymized reference captures. Check process ground truth, naming, bytes and latency. Verify the privacy review and source/license for every distributed fixture.
- [ ] Capture native rendering references and review the globe, star map, transition, accessibility and stress scenes on the reference configuration. Verify subsequent pixel comparisons against the reviewed baseline.
- [ ] Record three consecutive passing nightly runs including fuzzing, sanitizers, benchmark changes and advisories.

## GitHub release candidate

The published [0.0.1 release](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/releases/tag/0.0.1) ships Universal app and CLI archives and a shared checksum file. Use the checklist below for each new candidate.

- [ ] Set a new three-part version in Cargo and Xcode with `scripts/bump-version.sh X.Y.Z`. Review the changelog and merge into main.
- [ ] Run **Actions → Release → Run workflow** on main. The manual run builds and verifies a candidate. Inspect the `netglobe-distribution` artifact, including its bilingual notes.
- [ ] Verify both archives with `shasum -a 256 -c SHA256SUMS.txt`. Unzip the app, run `bash scripts/sign.sh --verify /path/to/NetGlobe.app` and verify the extracted CLI. Check arm64 and x86_64 slices, macOS 14 deployment targets, app/helper/CLI versions and signatures.
- [ ] Check that the app bundles its DB-IP country database and attribution. Both archives must include the project license, dependency notices, Rust standard-library notices and the Public Suffix List source rules and MPL 2.0 license.
- [ ] Download through a browser on a clean Mac account to exercise first-launch Gatekeeper behavior. Where macOS requires approval, verify the digest, open the app once and follow the **Open Anyway** prompt for that application in **Privacy & Security**. [Apple guidance](https://support.apple.com/en-us/102445)

## System and hardware

- [ ] On clean user accounts on macOS 14, 15, 26 and available newer supported systems, copy the app to Applications, launch offline and use demo and pcap replay as an ordinary user.
- [ ] Exercise terminal-authorized GUI capture, reject the authorization prompt, end a capture and start a new session. Check sleep/wake, interface changes and upgrade behavior on the same Mac.
- [ ] Verify retention, hostname controls, list import, interrupted DB downloads, clear-data confirmation, JSON/CSV exports and the removal of saved credentials. Check permission denial and the separation between the capture command and user interface.
- [ ] Run the measurements in [the performance plan](perf.md) on the reference Mac. Attach model, power state, raw traces and counters for the same candidate.

## Publication

- [ ] Tag the reviewed main commit with the exact Cargo version (for example, `git tag -a X.Y.Z <commit> -m "NetGlobe X.Y.Z"` and `git push origin refs/tags/X.Y.Z`). Numeric tags trigger publication to this repository. Manual workflow runs generate candidates.
- [ ] Confirm that the public release carries the app ZIP, CLI tar.gz and `SHA256SUMS.txt`, and that their SHA-256 values match the verified job. Download and check both packages from the public links.
- [ ] If publishing is interrupted, rerun the failed publishing job with the same build artifact. Existing asset digests are checked before a missing file is added to the draft. A published release with different assets requires a new version.
