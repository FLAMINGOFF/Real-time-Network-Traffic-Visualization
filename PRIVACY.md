# Privacy / 隐私

## Current build / 当前版本

The M0 version window reads two values from a local Rust library. It makes no network requests, opens no capture interface and creates no traffic history. Tool and dependency downloads during development are separate from app runtime.

M0 的版本窗口只读取本地 Rust 库中的两个值。应用不联网、不打开抓包接口，也不创建流量历史。开发时下载工具和依赖属于构建过程。

## Planned v1 data handling / v1 数据处理设计

| Data / 数据 | Storage and controls / 存放与控制 |
| --- | --- |
| Packets and handshake fragments / 数据包与握手片段 | Processed in memory and discarded after parsing. / 在内存中解析，随后丢弃。 |
| Active connections / 活动连接 | Kept in memory until five seconds after the flow ends. / 连接结束后在内存保留五秒。 |
| Connection summaries, traffic totals and alerts / 连接摘要、流量统计与告警 | Local SQLite history defaults to seven days. Retention is configurable from 0 to 90 days. Hostname recording is configurable. Trusted alerts and trust rules can persist until removed. / 历史保存在本地 SQLite，默认七天，可设为零至九十天。可关闭主机名记录。已信任告警和信任规则可保留至用户删除。 |
| Baselines and app identities / 基线与应用身份 | Local, with controls to relearn or clear data. / 本地保存，可重新学习或清除。 |
| Geographic databases and tracker lists / 地理数据库和追踪列表 | Stored on the Mac and replaced on update. Expired geographic databases are removed after the 30-day grace period. / 保存在 Mac 上，更新时替换。过期的地理库在三十天宽限期后删除。 |
| MaxMind credentials / MaxMind 凭据 | Stored in this Mac’s Keychain until the user deletes them. / 仅存于本机钥匙串，可由用户删除。 |
| Logs and exports / 日志与导出 | System-managed logs exclude IPs, hostnames, URLs, payloads and credentials. Exports require confirmation and go to a user-selected location. / 系统管理日志，不记录 IP、主机名、URL、包内容或凭据。用户确认后导出到所选位置。 |

The history database relies on the user's filesystem protection and FileVault. A retention period of zero disables traffic history. The design includes no analytics or crash-report uploads. The home position is inferred from the time zone or chosen by the user.

历史库依靠文件系统权限和 FileVault 保护。保留期设为零可关闭流量历史。设计不包含统计上报或崩溃报告上传。本机位置取自时区或用户手动选择。

## Planned outbound requests / v1 对外请求设计

- **MaxMind** downloads start after the user provides credentials. Update checks run at launch and every 24 hours. Authorization is removed before following cross-origin redirects. Deleting the saved credentials stops checks. / 输入凭据后可下载地理数据库。启动时和每隔二十四小时检查更新。跨域重定向前移除认证信息，删除凭据后停止检查。
- **Tracker subscriptions** fetch a user-selected URL at subscription time and every 24 hours using conditional request headers. Removing the subscription stops updates. / 添加追踪列表订阅时及之后每隔二十四小时请求所选 URL，使用条件请求头。删除订阅后停止更新。
- **Optional app updates** may check an appcast daily if Sparkle is included and the user enables checks. System profiling is disabled. / 如果以后集成 Sparkle，用户启用后可每日检查应用更新，关闭系统信息上报。

Observed IP addresses stay on the Mac. The capture helper makes no outbound connections. macOS controls its own Gatekeeper and certificate checks.

观测到的 IP 留在本机。抓包组件不主动联网。Gatekeeper 和证书检查由 macOS 管理。
