# Release acceptance

Record the source commit, archive SHA-256, runner or Mac model, architecture, macOS version and Xcode version with every result. Tick a gate only against the candidate being released. The shipping version and the build number must identify both the app and helper.

## 0.0.2 candidate tested on 2026-12-01

The local candidate used the application and capture code at `da259d9399ecbd93fa509eba12d05d2e00f308a5`, build number 2, on an 8 GiB Apple M3 Mac running macOS 27.2 and Xcode 16.2 (16C5032a). The x86_64 launch used Rosetta on that Mac.

- [x] `NG_BUILD_NUMBER=2 make release VERSION=0.0.2` produced the Universal app and CLI. Both Mach-O slices target macOS 14. The unpacked app and helper passed strict ad-hoc signature verification. The packager checked the DB-IP database, its fetch receipt and attribution, and checked the project, Rust and Public Suffix List notices in both archives.
- [x] `(cd build/dist && shasum -a 256 -c SHA256SUMS.txt)` verified the app ZIP (11,343,031 bytes, `ddaf306ccc56aea297f55a180db9b8bc666e8f695f451bdb2cffcfda38032b6b`) and the CLI tar.gz (6,614,839 bytes, `53c18136839f957e1fbeeb6c1e5d7883602933e4b245faab2f5512c5e0e1422b`).
- [x] `bash scripts/ci/verify-release.sh 0.0.2 build/dist arm64` launched the extracted app in demo mode and observed its 1282 × 800 window. Repeating with `x86_64` observed a 1272 × 794 window. The OS reported each requested process architecture and both instances exited. Each CLI reported version 0.0.2 and attributed the bundled HTTP test fixture to curl and `fixture.example`.

The hashes above identify the locally built files. The Publication section records the archives built on GitHub. First-launch Gatekeeper approval on a clean account, the nightly streak and reference-hardware performance remain open below.

## Source and CI

The [bootstrap run](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46389976687) built and launched the initial app. The [integration run](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46398399934) includes separate results for live network capture, Rust, Swift and lint. The [native curl recording](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46398391258) produced a sanitized 24-record arm64 PKTAP fixture on macOS 26.7.2. Its source-grounded metadata and hash are checked into `fixtures/pcap`.

- [ ] Build a clean checkout with `make bootstrap && make lint && make test && make app`. Run the helper harness, fuzz smoke and `make e2e-capture` on the configured runners. Retain failing logs and Xcode result bundles.
- [ ] Replay the synthetic fixture and the anonymized reference captures. Check process ground truth, naming, bytes and latency. Verify the privacy review and source/license for every distributed fixture.
- [ ] Capture native rendering references and review the globe, star map, transition, accessibility and stress scenes on the reference configuration. Verify subsequent pixel comparisons against the reviewed baseline.
- [ ] Record three consecutive passing nightly runs including fuzzing, sanitizers, benchmark changes and advisories.

  On 2026-12-01 UTC, main was `bcec25da9c7d16166ed68c25a0e82eacb44aac26`; the rendering and PKTAP fixes were open in separate PRs. The sole observed main schedule concluded **failure**, so the qualifying streak is **0/3**. For each future UTC schedule date, verify that the main SHA includes the merge of PR #19, then record the event, conclusion and run URL. A missing night or failed run breaks the streak. The repair branch's manual dispatch provides separate validation evidence. [Failed schedule](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46605538312) · [Workflow repair and dispatch](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/pull/19) · [Rendering](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/pull/18) · [PKTAP](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/pull/21)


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

## Publication of 0.0.2

- [x] Annotated tag `0.0.2` points to reviewed main commit `7df8e73be88b14948c25d67312bfeff6463379fb`. The tag-triggered workflow built the Universal archives. Native arm64 and Intel runners each launched the app and replayed the CLI fixture. [Tagged source](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/tree/0.0.2) · [Release workflow](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46568234415)
- [x] Downloaded all three assets from the public release without signing in. Their sizes and SHA-256 values matched the GitHub asset metadata. Running `shasum -a 256 -c SHA256SUMS.txt` also verified both archives against the downloaded manifest. The extracted app, helper and CLI each contained arm64 and x86_64 slices. Strict signature verification passed and the public CLI replayed `fixtures/pcap/terminal-loopback-http.pcap`. [Public release and downloads](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/releases/tag/0.0.2)
- [x] The first publication attempt created a draft. Rerunning the failed job with the original build artifact published the three files under release ID `464260430`. [First attempt](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46568234415/job/142385554961) · [Successful retry](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46568234415/job/142386169959)

| Public 0.0.2 file | Bytes | SHA-256 |
| --- | ---: | --- |
| `NetGlobe-0.0.2-macOS-universal.zip` | 11,343,123 | `709cb17ee55085ceede10c87e9f5168fe5947d5981f66b3af46302a9453fbe67` |
| `netglobe-cli-0.0.2-macos-universal.tar.gz` | 6,693,326 | `04404032713e90d1c002376ed1aac3926abc6c3151a963d2773b459bf53eb940` |
| `SHA256SUMS.txt` | 209 | `52c713a2e71ddf22ad57cbdcf12450e8e603b4dcfae43aee95633e514597ddb2` |

## Public 0.0.2 cold-launch verification, 2 December 2026

- [x] Downloaded the public 0.0.2 ZIP and checksum manifest, verified ZIP SHA-256 `709cb17ee55085ceede10c87e9f5168fe5947d5981f66b3af46302a9453fbe67`, installed in `/Applications/NetGlobe.app`, compared the installed files to the extracted archive and verified the Universal binary and ad-hoc signature.
- [ ] Cold-cache process launch to first presented drawable ≤ 1.5 s. On the M3, the installed public application took **2,890 / 2,043 / 3,398 ms**. All three exceeded the budget. Each run used a fresh process after a successful disk-cache purge. Reproduce with `python3 scripts/measure-presentation.py launch /Applications/NetGlobe.app --purge-cache --samples 3`. The historical local candidate has a different digest. [Raw times, public archive and installed executable hashes](measurements/m3-macos27-20261202/public-0.0.2-cold-launch.json)

## Isolated privacy checks, 2 December 2026

- [x] In a fresh temporary store, zero-day retention removed recorded flow and minute history immediately. The setting survived restart and five subsequent replay packets produced no history.
- [x] The clear-data engine command used by Preferences emptied all eight seeded recording tables and all four non-schema metadata entries. Counts remained zero after reopening.
- [x] The production diagnostics exporter wrote four expected ZIP members. Five synthetic source-log canaries covering IPv4, IPv6, hostname, interface and credential had zero matches in the archive. The allowed event and packet counter survived. [Method, raw counts and synthetic ZIP](measurements/m3-macos27-20261202/privacy/README.md)
- [x] On the M3, the real Preferences dialog dismissed on Cancel and displayed “Recorded data cleared.” after confirmation. The UI test ran against a re-signed, isolated copy of the public ZIP using its synthetic demo. [Test name, native UI actions and result counts](measurements/m3-macos27-20261202/privacy/clear-dialog.json)
- [ ] Check the removal of a deliberately saved test credential in a disposable account and exercise first launch on the remaining macOS versions.

The replacement dependency PR uses the same manifest and lockfile patch as the closed #16. The workspace and helper test output, all-target lint result and stable patch IDs identify the tested revision. [M3 test output](measurements/m3-macos27-20261202/dependency-upgrade.txt) · [Dependency PR](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/pull/22)

## Terminal capture to screen, 2 December 2026

The M3 observer paired each of 30 real, local HTTP CONNECT requests with the first foreground Metal drawable containing its flow. In the classic-pcap control, the p95 was 1,215.708 ms with ordinary delivery and 240.351 ms with immediate delivery. Both runs used the same measured executable. The PKTAP default delivery control was measured separately. [Per-packet timestamps, build identity and reproduction](measurements/m3-macos27-20261202/packet-presentation.md)

- [x] The M3 measured **254.677 ms p95** from a real kernel-timestamped packet to the first foreground drawable containing its flow using the production terminal command from `7c843c6`. All 30 controlled loopback CONNECT requests were matched. On the preceding capture revision the default PKTAP command yielded 1,063.564 and 1,169.034 ms p95, while the same binary with immediate delivery yielded 239.647 ms. This measurement used an instrumented native build. Public-package identity was verified separately for cold launch. [Formal sample and raw drawable times](measurements/m3-macos27-20261202/packet-presentation-pktap-production.json.gz) · [Build digests](measurements/m3-macos27-20261202/packet-presentation-pktap-builds.json)

- [x] With the terminal capture fix, the ordinary-user engine on macOS 15.8.2 and 26.7.2 attributed both exited root-owned curl connections to the verified kernel PID and name. [Original JSON from both native jobs](measurements/capture-46816630922/README.md)
- [ ] Deferred by Frank on 2026-12-02. Measure at least 98% TCP byte attribution during ten real minutes of browser, App Store update and terminal traffic on an active VPN, and verify a tunnel route on the globe.
