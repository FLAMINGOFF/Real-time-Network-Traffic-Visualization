# Metal rendering references

The eight 1600×1000 PNGs in `apps/macos/NetGlobeTests/Snapshots/` were visually reviewed from the macOS 26 arm64 capture with Xcode 26.3, PR head `5546eaa`. The original ZIP has SHA-256 `71abef87b05362bb5215b95df3064a2d6aee3d8e1ccf94de78118f6beec49306`. [GitHub Actions capture and artifact](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46412863703/artifacts/15374989878)

On Apple Silicon, `RenderSnapshotTests/testRenderReferenceScenes` renders each scene and compares sRGB RGBA channel values on a 0–255 scale. Up to 0.5% of pixels may differ by more than 2 in any channel. The mean absolute difference across all channels must stay at or below 0.5. Intel runs the real Metal smoke test. To review a change, use the capture workflow and inspect its images before replacing any checked-in reference.
