# 设计文档验收记录

源码包含 M0 到 M7 涉及的各个模块。发布清单仍有开放条目，当前版本是开发构建。下面的结果只适用于所列输入、设备和测试。

| 设计需求 | 可以复核的实现或结果 | 尚需实测 |
| --- | --- | --- |
| FR-01 ～ FR-05 抓包、计数、归属、命名 | macOS 运行器捕获受控 curl 流量，校验进程、双向字节及 TLS SNI。回放覆盖 TCP、DNS、HTTP、IPv6 分片、ECH、QUIC v1/v2 和代理。 | Wi-Fi、以太网、桥接和 VPN 的实机接口字节误差，以及多应用真实流量的 98% 归属率。 |
| FR-06、FR-26 定位与 RTT | MaxMind 公开测试库验证本地查询，国家库使用国家级坐标。测试覆盖握手 RTT、定位误差和 VPN 排除条件。 | 实际账号下载、长时间更新，以及真实 anycast 端点的判断质量。 |
| FR-07 ～ FR-13 地球、星图与检查器 | SwiftUI 窗口、Metal 渲染、搜索、拾取、按应用筛选、进程与连接检查器均有源码。Rust 测试验证 10 万流、5,000 条路径、帧上限及稳定标识。 | 参考 Mac 的视觉核对、拾取、10 万行滚动流畅度与持续帧率。 |
| FR-14 ～ FR-19 检测、告警与历史 | 规则回放覆盖 15 个信号。起步列表含 300 个域名。测试验证代理归属、NAT 去重、SQLite 保留期限、历史导出和信任设置。 | 独立标注的误报数据，以及系统通知授权、操作按钮与长时间真实使用。 |
| FR-20 ～ FR-24 演示、CLI、导出、语言与无障碍 | 支持演示与 pcap 回放，提供终端实时视图、JSON/CSV 导出、中英文界面、减弱动态效果和替代配色。 | VoiceOver 人工操作、各显示器缩放比例和不同语言的完整窗口检查。 |
| FR-25 抓包服务 | 开发服务支持独立 socket，生产流程使用 SMAppService 注册、双向校验签名、修复及卸载。自动化覆盖协议与多客户端连接。 | Developer ID 签名构建在干净用户中的系统审批、升级、更换、禁用及卸载。 |
| M6、M7 性能与分发 | 包含性能探针、基准、双架构打包、许可证汇总、签名、公证、DMG 和 Homebrew 模板。 | 参考 Mac 性能硬指标、三个连续夜间绿灯、macOS 14 实机冒烟、macOS 27 干净账户的签名服务安装与升级、签名公证与正式分发。 |

在仓库根目录运行 `cargo test -p ng-engine --test replay` 验证语义，运行 `cargo test -p ng-ffi --lib replay_matches_golden` 核对每秒帧与归属。回放样本分为一组真实、受控、脱敏的本机 curl 连接和十组合成场景。各自的生成方式、基准数据和用途见[夹具来源登记](../fixtures/SOURCES.md)。

macOS 26.7.2 的 arm64 虚拟机在本机回环分别接收约 1 和 5 Gbit/s 的 TCP 流量，各持续 60 秒。两次的内核、接口和客户端丢包计数均为零，助手进程分别占用约 8% 和 31% 的单核 CPU。该次 10 万连接测试的引擎 tick 为 50.64 ms、帧构建为 65.89 ms（各取 10 组测量的 p99）。[原始记录与测试条件](perf.md)

## 本机验证 · 2026 年 11 月 30 日

在 Apple M3（8 GiB、macOS 27.2、Xcode 16.2）上，`cargo test --workspace --locked` 通过 65 项测试，独立的抓包服务测试通过 2 项。`make lint` 和开发应用构建均通过。常规 XCTest 通过 11 项，`make swift-bench` 的 3 项性能测试也全部通过。Debug 下，从 10 万条连接中读取并解码 500 行平均耗时 264 ms，上传图元为 25 ms，离屏绘制带标签的地球为 24 ms。本机完成了首次设置，演示数据在地球、星图和连接表中可见，连接表显示六条连接。[演示窗口截图](measurements/m3-macos27-20261130/demo-window.jpg)

10 万条常驻连接的候选引擎在两次对照中的 tick p99 分别为 43.48 ms 和 56.24 ms，均超过 10 ms 预算。运行次序和整机换页影响了前后版本的比较。独立进程加载 10 万条 UDP 连接并更新一次后，候选引擎的内存占用为 129.9 MiB，5,000 路径演示场景为 145.6 MiB。完整应用的硬件指标仍待参考机验收。[逐 tick 原始数据](measurements/m3-macos27-20261130/tick-latency.json) · [引擎内存取样](measurements/m3-macos27-20261130/engine-memory.json) · [测量条件](perf.md)

同一候选代码在 GitHub 的 macOS 26.7.2 arm64 运行器上，连续测量 720 次得出常驻引擎 tick p99 为 8.97 ms。1 Gbit/s 回环抓包运行 60 秒，内核丢包为零，助手占单核 CPU 的 11.76%。5 Gbit/s 时，内核报告 533 次丢包。[原始测量与运行器配置](measurements/macos26-46412611357/) · [GitHub Actions](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46412611357)

截至 2026 年 11 月 30 日，仓库的公开发行列表为空，设计指定的公开 Homebrew tap 尚不可访问。主仓库已提供其初始说明、安装测试工作流与两种软件包模板。[仓库 Actions](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions) · [发布验收清单](release-checklist.md)
