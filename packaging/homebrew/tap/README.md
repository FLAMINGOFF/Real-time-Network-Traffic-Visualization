# NetGlobe Homebrew packages

This tap distributes the signed macOS app and the command-line tool for inspecting per-application traffic. The release workflow installs the two package definitions when a signed release is published. [NetGlobe source and release notes](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization)

Install either package after its release.

```sh
brew install --cask flamingoff/tap/netglobe
brew install flamingoff/tap/netglobe-cli
```

The cask installs a Universal Mac app. Select demo mode to explore the interface or approve the capture helper in System Settings to observe real traffic. The formula builds the CLI from source. The fully qualified commands grant Homebrew trust for each named package. [Homebrew tap trust](https://docs.brew.sh/Tap-Trust)

Remove the capture helper from the app's settings before uninstalling the cask. [Troubleshooting and cleanup](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/blob/main/docs/troubleshooting.md)
