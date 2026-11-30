# NetGlobe

[简体中文](README.zh-CN.md)

NetGlobe visualizes outbound and inbound connections by application on a Metal globe and an app-to-service star map. Its local Rust engine accounts for traffic, parses visible handshake metadata and supplies the macOS interface and the `netglobe` CLI.

![NetGlobe on macOS, showing six simulated connections and their applications](docs/measurements/m3-macos27-20261130/demo-window.jpg)

## Run the development build

Build on a Mac with Xcode 26, Homebrew and rustup. The application targets macOS 14 and later. Start in the directory containing this Makefile. If you downloaded a source archive, extract it first.

```sh
make run
```

The signed release will use `brew install --cask flamingoff/tap/netglobe` for the app and `brew install flamingoff/tap/netglobe-cli` for the CLI once the Homebrew packages are published.

For country locations in live traffic, run `make dbip` before `make app` to bundle the offline country database. You can also import your own MaxMind City database in Settings. Endpoints without location data appear as Unknown.

In the first-run setup, choose demo mode to explore simulated connections without capture privileges. Switch between the globe, star map, connection table and alerts from the toolbar. Use **File → Open capture…** to replay a local classic pcap. To try the bundled fixture from a terminal:

```sh
cargo run --locked -p ng-cli -- replay --json fixtures/pcap/synthetic-terminal-http.pcap
```

For a development capture from a terminal on a Mac, build as your normal user and run the resulting CLI with capture privileges:

```sh
cargo build --locked -p ng-cli
sudo ./target/debug/netglobe watch --json --seconds 10
```

The GUI's installed capture helper uses macOS Service Management and mutual code-signature verification. Production installation requires a consistently signed app and helper. A local source build is sufficient for demo and replay.

To exercise live GUI capture in Debug, run `make dev-helper` in one terminal and launch the Debug app from a second terminal with `open build/DerivedData/Build/Products/Debug/NetGlobe.app --args -NGSource devHelper`. Choose the development helper in the source selector if the app is already running. Stop the foreground helper with Control-C when finished.

Run `make test` for the Rust and Xcode suites, `make e2e-capture` for a live capture check and `make lint` for repository checks. Release and reference-hardware checks are tracked separately. [Release checklist](docs/release-checklist.md) · [Capture details](docs/capture.md) · [Privacy](PRIVACY.md) · [License](LICENSE)
