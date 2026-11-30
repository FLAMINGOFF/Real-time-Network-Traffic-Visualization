# NetGlobe

[简体中文](README.zh-CN.md)

NetGlobe is a macOS project for seeing which apps connect to which destinations and how much traffic they send and receive. The planned 3D globe uses Metal, with a Rust engine for traffic analysis and a SwiftUI interface.

**In development · M0.** The first window displays the build version and ABI read from the Rust static library. This milestone runs as a regular user and captures no traffic. Packet capture starts in M1 and globe rendering in M4.

## Build and run on a Mac

Use a Mac with Xcode 26, its command-line tools, Homebrew and rustup. The deployment target for the app is macOS 14. If several copies of Xcode are installed, select Xcode 26 before building.

```sh
make bootstrap
make test
make app
open build/DerivedData/Build/Products/Debug/NetGlobe.app
```

The local Debug window should display `NetGlobe 0.0.1+0 · ABI 1`. Debug uses ad hoc signing. To exercise just the Rust workspace, run `cargo test --workspace --locked` from the repository root.

See the [contributing guide](CONTRIBUTING.md) for build targets and the [M0 checklist](docs/release-checklist.md) for macOS verification. Code is licensed under [Apache-2.0](LICENSE).
