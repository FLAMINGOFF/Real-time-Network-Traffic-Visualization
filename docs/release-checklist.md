# M0 verification

Record the commit, machine architecture, macOS version and Xcode version alongside the results in the milestone pull request.

- [ ] On a clean checkout on a Mac with Xcode 26, run `make bootstrap && make test && make app`.
- [ ] Open `build/DerivedData/Build/Products/Debug/NetGlobe.app` as the logged-in user. The window should display `NetGlobe 0.0.1+0 · ABI 1` for M0 with the default build number. Attach a screenshot or record the observed text. No helper installation or administrator prompt is expected.
- [ ] Record passing lint, Rust and Swift jobs on the configured macOS runners. Check that the Swift tests read the Rust build version across the C ABI.
- [ ] Run the commit metadata self-test. Verify that a stale C header and a prohibited HTTP-client dependency both fail their respective guards. Link the negative-check evidence in the pull request.
