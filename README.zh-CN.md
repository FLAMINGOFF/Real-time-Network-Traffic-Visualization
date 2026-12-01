# NetGlobe

[设计文档验收记录](docs/verification.zh-CN.md)

NetGlobe 把 macOS 应用的网络连接画在三维地球上。切换到星图可以看哪些应用连向同一服务，也可以在连接表里查看进程、目标、协议和上下行流量。[English](README.md)

![NetGlobe 的 macOS 实机窗口，显示六条模拟连接及其所属应用](docs/measurements/m3-macos27-20261130/demo-window.jpg)

## 在 Mac 上启动

开发构建需要 Xcode 26、Homebrew 和 rustup。应用支持 macOS 14 及以上版本。如果下载的是源码压缩包，先解压，在包含 Makefile 的目录打开终端。

```sh
make run
```

首次打开时，在向导中选择演示模式即可看到模拟流量，无需管理员权限。用工具栏切换地球、星图、连接和告警。通过“文件”菜单打开本机的经典 pcap 抓包文件，可以回放已有流量。

项目计划在签名、公证和安装验收通过后发布 Homebrew 软件包。届时图形界面的安装命令为 `brew install --cask flamingoff/tap/netglobe`，命令行工具为 `brew install flamingoff/tap/netglobe-cli`。当前开发版使用上面的 `make run` 启动。

要让实时连接在地球上显示国家位置，可在 `make app` 前运行 `make dbip` 下载离线国家库。如果已有自己的 MaxMind City 数据库，也可以在应用的地理数据设置中导入。地理库缺失时，连接表仍会显示流量，地图会把这些端点标为“未定位”。

在终端回放项目自带的样例：

```sh
cargo run --locked -p ng-cli -- replay --json fixtures/pcap/synthetic-terminal-http.pcap
```

若要在开发机观察十秒钟的真实流量，先以普通用户构建，再授予抓包进程所需权限：

```sh
cargo build --locked -p ng-cli
sudo ./target/debug/netglobe watch --json --seconds 10
```

正式版图形界面的实时模式通过 macOS 注册抓包服务，并核验应用和服务的签名。演示与回放可直接在本地源码构建中使用。

用 Debug 图形界面查看本机实时流量时，在一个终端运行 `make dev-helper`。然后在另一个终端运行 `open build/DerivedData/Build/Products/Debug/NetGlobe.app --args -NGSource devHelper`。如果应用已经打开，在数据源菜单选择开发抓包服务。结束时在第一个终端按 Control-C。

`make test` 运行 Rust 和 Xcode 测试，`make e2e-capture` 验证真实抓包。发布签名、公证、硬件性能及系统兼容性各有独立验收项。[发布验收清单](docs/release-checklist.md) · [抓包实现](docs/capture.md) · [隐私说明](PRIVACY.md)
