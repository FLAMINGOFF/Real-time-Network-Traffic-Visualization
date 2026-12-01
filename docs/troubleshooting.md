# Troubleshooting

**The GitHub download contains a Makefile and Rust files.** Download the NetGlobe macOS Universal ZIP under Assets and extract the app. To build from the source archive instead, follow the build instructions in the README. [GitHub Releases](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/releases)

**The app opens in demo mode.** Simulated connections work without capture permissions. For a repeatable test with a file, open `fixtures/pcap/synthetic-terminal-http.pcap`. Keep its matching `.procs.json` beside it to retain replay process attribution.

**Local capture needs approval.** The 0.0.1 download supports live capture in the CLI. In versions with terminal-authorized GUI capture, select the live source and run the command shown for that session. Keep Terminal open while capturing. For a separately signed deployment using the registered daemon, check the service in System Settings → General → Login Items & Extensions.

**A signed helper reports a version mismatch.** Quit older copies of the app and open the intended copy from Applications. Compare the displayed version and build number, then use the capture settings to repair the component. The protocol requires the client and helper to match.

**A destination appears as unknown.** Check the geographic database slots in Settings. The optional DB-IP fallback provides country-level information. A local City database can add coordinates. Private addresses, VPN gateways and proxy traffic can produce different or less precise results.

**A connection has no hostname.** Check the flow's name source. NetGlobe can parse visible DNS, HTTP Host and suitable TLS or QUIC handshake metadata. Encrypted DNS, encrypted ClientHello and a capture started mid-connection can leave the name unresolved.

**A build fails to find Xcode.** Run `xcodebuild -version` and check `xcode-select -p`. Select an installed Xcode 26 application and run `make bootstrap` followed by `make project`. XcodeGen creates the project and the Rust build supplies the XCFramework.
