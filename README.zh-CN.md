# NetGlobe

[English](README.md)

NetGlobe 是一个 macOS 网络流量可视化项目。它计划用 3D 地球展示本机应用连接的目的地以及收发流量。Rust 负责流量分析，SwiftUI 提供界面，Metal 负责绘制地球。

**开发中 · M0。** 首个窗口显示从 Rust 静态库读取的构建版本和 ABI 号。此阶段以普通用户身份运行，不采集流量。抓包从 M1 开始，地球渲染在 M4 实现。

## 在 Mac 上构建和运行

开发机需要 Xcode 26 及其命令行工具、Homebrew 和 rustup。应用部署目标为 macOS 14。如果安装了多个 Xcode，请先选中 Xcode 26。

```sh
make bootstrap
make test
make app
open build/DerivedData/Build/Products/Debug/NetGlobe.app
```

本地 Debug 窗口应显示 `NetGlobe 0.0.1+0 · ABI 1`，构建时使用本机临时签名。单独验证 Rust 工作区可在仓库根目录运行 `cargo test --workspace --locked`。

构建目标见[贡献指南](CONTRIBUTING.md)，macOS 验收步骤见[M0 清单](docs/release-checklist.md)。代码采用 [Apache-2.0 许可证](LICENSE)。
