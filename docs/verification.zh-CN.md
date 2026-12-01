# 设计文档验收记录

0.0.1 已在 GitHub Releases 发布。本表按需求记录主线开发、自动化验证与仍需人工验收的项目，测量结果以所列输入和设备为准。

| 设计需求 | 可以复核的实现或结果 | 尚需实测 |
| --- | --- | --- |
| FR-01 ～ FR-05 抓包、计数、归属、命名 | macOS 运行器捕获受控 curl 流量，校验进程、双向字节及 TLS SNI。在本地 M3 上生成 4,096 个 UDP 回环数据报，NetGlobe 与 netstat 的输入和输出计数均为 4,308,992 字节。回放覆盖 TCP、DNS、HTTP、IPv6 分片、ECH、QUIC v1/v2 和代理。 [回环计数](../scripts/ci/loopback-accounting.py) · [协议向量](../crates/ng-parse/tests/protocols.rs) · [回放用例](../crates/ng-engine/tests/replay.rs) | Wi-Fi、以太网、桥接和 VPN 的实机接口字节误差，以及多应用真实流量的 98% 归属率。 |
| FR-06、FR-26 定位与 RTT | MaxMind 公开测试库验证本地查询，国家库使用国家级坐标。测试覆盖握手 RTT、定位误差和 VPN 排除条件。 [公开数据库测试](../crates/ng-geo/tests/public_databases.rs) | 实际账号下载、长时间更新，以及真实 anycast 端点的判断质量。 |
| FR-07 ～ FR-13 地球、星图与检查器 | SwiftUI 窗口、Metal 渲染、搜索、拾取、按应用筛选、进程与连接检查器均有源码。Rust 测试验证 10 万流、5,000 条路径、帧上限及稳定标识。 [帧验证](../crates/ng-ffi/src/frame_tests.rs) · [原生渲染测试](../apps/macos/NetGlobeTests/RenderSnapshotTests.swift) | 参考 Mac 的视觉核对、拾取、10 万行滚动流畅度与持续帧率。 |
| FR-14 ～ FR-19 检测、告警与历史 | 规则回放覆盖 15 个信号。起步列表含 300 个域名。测试验证代理归属、NAT 去重、SQLite 保留期限、历史导出和信任设置。 [规则用例](../crates/ng-engine/src/rule_tests.rs) · [告警生命周期](../crates/ng-engine/tests/alert_events.rs) | 独立标注的误报数据，以及系统通知授权、操作按钮与长时间真实使用。 |
| FR-20 ～ FR-24 演示、CLI、导出、语言与无障碍 | 支持演示与 pcap 回放，提供终端实时视图、JSON/CSV 导出、中英文界面、减弱动态效果和替代配色。 [首次启动与导航](../apps/macos/NetGlobeUITests/LaunchTests.swift) · [回放夹具登记](../fixtures/SOURCES.md) | VoiceOver 人工操作、各显示器缩放比例和不同语言的完整窗口检查。 |
| FR-25 抓包服务 | 公开版后续修订通过终端按次授权，让普通权限的 GUI 读取系统抓包进程的输出。独立签名服务保留双向认证。 [会话传输测试](../crates/ng-ffi/src/runtime/terminal/tests.rs) · [原生客户端测试](../apps/macos/NetGlobeTests/EngineClientTests.swift) | 干净账户从下载到首次授权、停止、再次启动和升级的完整操作。 |
| M6、M7 性能与分发 | 包含性能探针、基准和两种架构的打包校验。0.0.1 已发布应用 ZIP、CLI 压缩包及 SHA-256。 [测量记录](perf.md) · [发布工作流](../.github/workflows/release.yml) | 参考 Mac 全部性能指标、连续三天的夜间任务、macOS 14 实机冒烟，以及干净账户下载后的 Gatekeeper 放行与实时捕获。 |

在仓库根目录运行 `cargo test -p ng-engine --test replay` 验证语义，运行 `cargo test -p ng-ffi --lib replay_matches_golden` 核对每秒帧与归属。回放样本分为一组真实、受控、脱敏的本机 curl 连接和十组合成场景。各自的生成方式、基准数据和用途见[夹具来源登记](../fixtures/SOURCES.md)。

macOS 26.7.2 的 arm64 虚拟机在本机回环分别接收约 1 和 5 Gbit/s 的 TCP 流量，各持续 60 秒。两次的内核、接口和客户端丢包计数均为零，助手进程分别占用约 8% 和 31% 的单核 CPU。该次 10 万连接测试的引擎 tick 为 50.64 ms、帧构建为 65.89 ms（各取 10 组测量的 p99）。[原始记录与测试条件](perf.md)

## 本机验证 · 2026 年 11 月 30 日

在 Apple M3（8 GiB、macOS 27.2、Xcode 16.2）上，`cargo test --workspace --locked` 通过 66 项测试，独立的抓包服务测试通过 2 项。`make lint` 和开发应用构建均通过。常规 XCTest 通过 11 项，`make swift-bench` 的 3 项性能测试也全部通过。Debug 下，从 10 万条连接中读取并解码 500 行平均耗时 264 ms，上传图元为 25 ms，离屏绘制带标签的地球为 24 ms。本机完成了首次设置，演示数据在地球、星图和连接表中可见，连接表显示六条连接。[演示窗口截图](measurements/m3-macos27-20261130/demo-window.jpg)

10 万条常驻连接的候选引擎在两次对照中的 tick p99 分别为 43.48 ms 和 56.24 ms，均超过 10 ms 预算。运行次序和整机换页影响了前后版本的比较。独立进程加载 10 万条 UDP 连接并更新一次后，候选引擎的内存占用为 129.9 MiB，5,000 路径演示场景为 145.6 MiB。完整应用的硬件指标仍待参考机验收。[逐 tick 原始数据](measurements/m3-macos27-20261130/tick-latency.json) · [引擎内存取样](measurements/m3-macos27-20261130/engine-memory.json) · [测量条件](perf.md)

同一候选代码在 GitHub 的 macOS 26.7.2 arm64 运行器上，连续测量 720 次得出常驻引擎 tick p99 为 8.97 ms。1 Gbit/s 回环抓包运行 60 秒，内核丢包为零，助手占单核 CPU 的 11.76%。5 Gbit/s 时，内核报告 533 次丢包。[原始测量与运行器配置](measurements/macos26-46412611357/) · [GitHub Actions](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46412611357)

0.0.1 的下载文件对应提交 `b559113`。该版图形界面支持演示和回放，实时捕获可通过 CLI 使用。当前审计修订的验收按后续提交单独记录。[0.0.1 发布页](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/releases/tag/0.0.1) · [发布验收清单](release-checklist.md)

## 2026 年 12 月 1 日 · 回环接口字节计数

在 Apple M3（macOS 27.2）上，测试将 4,096 个 1,024 字节的 UDP 数据报从一个临时回环端口发送到另一个端口。系统抓包过滤器只放行该地址和端口对。NetGlobe 通过 CLI 回放同一批真实数据报，得到 4,308,992 个 IP 字节。同期 `netstat -ibn -I lo0` 的输入、输出增量分别为 4,308,992 和 4,308,992 字节。两个方向各自误差均为 0%。这次计数依赖回环接口的 IP 层语义，物理接口和 VPN 需单独测量。

在安静的 Mac 上运行 `cargo build --locked -p ng-cli`，然后运行 `python3 scripts/ci/loopback-accounting.py target/debug/netglobe`。测试输出 NetGlobe 字节数、内核双向增量和误差，任一方向超过 1% 时返回失败。需要读取本机 BPF 的权限。[测试脚本](../scripts/ci/loopback-accounting.py)

GitHub 的 macOS 26 运行器在修复提交 `da259d9` 上独立得到相同的 4,308,992 字节和 0% 回环误差。同一作业还验证了真实 TCP/TLS 流的 PKTAP 进程归属，并将按端口过滤的系统 tcpdump 输出交给终端捕获引擎，确认写端关闭前已能查到测试连接。修正就绪消息读取后，macOS 15 也通过了相同的三项抓包检查。[macOS 15 抓包作业](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46564278309/job/142359357568) · [macOS 26 抓包作业原始日志](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46562669790/job/142353817452)

同机对照的两个候选进程各测 720 次，10 万条常驻流的引擎 tick p99 分别为 5.29 ms 和 2.39 ms，均低于 10 ms。两个基线进程分别为 2.93 和 3.36 ms。实时帧构建的中位数从约 8.15 ms 降至约 5.74 ms。另一次 5,000 路径、高画质的实际呈现测试完成 691 个 GPU 与画面回调，地球、星图、过渡三种模式的 GPU p95 均高于 8 ms。合成引擎帧到显示的 p95 为 177.77 ms；真实网络包到可见像素的延迟仍待验。[性能条件与原始测量](perf.md)
