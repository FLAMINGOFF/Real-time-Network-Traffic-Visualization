# Privacy · 隐私

NetGlobe examines connections locally. The capture service reads packet headers, byte counts and bounded pieces of handshake traffic to infer protocols and names. The app associates endpoints with processes and looks up geography using local databases.

NetGlobe 在本机分析连接。抓包服务读取包头、字节数和有限长度的握手数据，应用据此推断协议和目标名称，再用本地数据库查询地理位置。网络加密、代理、共享地址和进程退出都会影响推断结果。

In a terminal-authorized session, the system capture command streams packets through a private local FIFO to the app. The FIFO transfers bytes in memory. NetGlobe removes the session path when capture ends. The same flow-history and export settings apply.

按次在终端授权时，系统抓包程序通过当前用户专用的本机管道把数据送给应用。管道在内存中传输数据，结束会话后应用会清理管道。连接摘要和导出仍遵循下表中的设置。

| Information | Where it goes |
| --- | --- |
| Headers and handshake fragments | In-memory capture and analysis buffers. The explicit CLI developer recording command writes a pcap and process sidecar to the requested local path. A recording can contain sensitive network traffic. |
| Local and remote endpoints, process identity, times and byte counts | Live capture can keep flow summaries in the user's local NetGlobe SQLite database. The default history period is seven days. Retention accepts 0–90 days. |
| Hostnames | Disabling hostname recording limits stored flow summaries to the registrable domain. Live inspection and explicit exports can still display the observed name. |
| Alerts, trust rules, trackers and learned destinations | Stored locally with application preferences and history. Acknowledging a finding changes its status. The data controls can clear the store. |
| Demo and pcap replay | Each session keeps its flow history in memory. The app can read user-installed geographic databases for local lookups. |
| Exported tables | Saved as JSON or CSV at the path selected in the app or CLI. The exported file remains until its owner removes it. |
| Device location | Inferred from the selected city or the system time zone. |

The macOS app uses the user's Application Support directory for its local state and the Keychain for a saved MaxMind license key. FileVault and the user's filesystem permissions protect local records at rest. The app does not encrypt the SQLite database separately.

macOS 应用把数据保存在用户的 Application Support 目录，将选择保存的 MaxMind 密钥放在钥匙串中。数据库依赖文件权限和 FileVault。演示与回放不写入真实流量历史。导出的文件和开发者主动录制的 pcap 会保留在所选目录中。

## Outbound requests

- The app can download City or ASN editions from MaxMind when configured. Downloads use HTTPS. The downloader limits size, verifies a checksum when the upstream server supplies one, and strips credentials on cross-origin redirects. The configured CLI updater only contacts the listed database download hosts.
- Adding a tracker subscription fetches the URL supplied by the user. The app uses conditional HTTPS requests to refresh saved subscriptions during local capture. Removing a subscription stops its future checks.
- Fetching the DB-IP country database and map assets during development or packaging contacts their upstream providers. Runtime lookups of observed destinations use local data.

项目不提供遥测或崩溃上传，抓包服务只与本机客户端通信。用户配置的地理库和订阅更新会联系各自的提供方。应用不会把观察到的 IP 发给在线定位服务。
