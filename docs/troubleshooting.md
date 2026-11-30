# Troubleshooting

**The GitHub download contains a Makefile and Rust files.** Extract the development source archive, open Terminal inside its NetGlobe directory, and run the build commands in the README. A macOS runner's Debug artifact contains a built application when the corresponding app job completes.

**The app opens in demo mode.** Simulated connections work without capture permissions. For a repeatable test with a file, open `fixtures/pcap/synthetic-terminal-http.pcap`. Keep its matching `.procs.json` beside it to retain replay process attribution.

**Local capture needs approval.** Open Settings in NetGlobe and inspect the capture component's status. An installed service showing “Approval required” can be enabled through System Settings → General → Login Items & Extensions. A production build needs a signed app and embedded helper from the same team. Inspect the helper state and use Repair after replacing an installed app.

**A version mismatch is reported.** Quit older copies of the app and open the intended copy from Applications. Compare the displayed version and build number, then use the capture settings to repair the component. The protocol requires the client and helper to match.

**A destination appears as unknown.** Check the geographic database slots in Settings. The optional DB-IP fallback provides country-level information. A local City database can add coordinates. Private addresses, VPN gateways and proxy traffic can produce different or less precise results.

**A connection has no hostname.** Check the flow's name source. NetGlobe can parse visible DNS, HTTP Host and suitable TLS or QUIC handshake metadata. Encrypted DNS, encrypted ClientHello and a capture started mid-connection can leave the name unresolved.

**A build fails to find Xcode.** Run `xcodebuild -version` and check `xcode-select -p`. Select an installed Xcode 26 application and run `make bootstrap` followed by `make project`. XcodeGen creates the project and the Rust build supplies the XCFramework.
