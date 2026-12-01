## macOS downloads

NetGlobe runs on Apple silicon and Intel Macs with macOS 14 or later.

- [Download the Mac app](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/releases/download/{version}/NetGlobe-{version}-macOS-universal.zip). Unzip the file, move `NetGlobe.app` to Applications and open it. Choose Demo or use **File → Open Capture** to replay a local pcap without administrator privileges. Choose **Capture with Terminal…** to generate a one-session command for live capture on your own Mac. Run it in Terminal and authenticate when asked. Control-C ends the capture.
- [Download the command-line tool](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/releases/download/{version}/netglobe-cli-{version}-macos-universal.tar.gz). Extract the archive and run `./netglobe watch --demo --json --seconds 5` from its directory. To capture live traffic on your own Mac, run `sudo ./netglobe watch --json --seconds 10`.
- [Download SHA256SUMS.txt](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/releases/download/{version}/SHA256SUMS.txt) alongside both archives and run `shasum -a 256 -c SHA256SUMS.txt`.

These binaries carry local ad-hoc signatures and are not Apple-notarized. If macOS blocks the app after you try to open it, verify the checksum and review the per-app **Open Anyway** option in **System Settings → Privacy & Security**. [Apple’s guidance](https://support.apple.com/en-us/102445)

## 简体中文

支持 macOS 14 及以上的 Apple 芯片与 Intel Mac。下载上方的 Mac 应用，解压后拖入「应用程序」。演示和本地 pcap 回放无需管理员权限。在图形界面选择 **通过终端捕获…**，按提示在终端执行本次命令并授权，按 Control-C 停止抓包。命令行工具也可独立捕获流量。

请将两个下载包和校验清单放在同一目录，运行 `shasum -a 256 -c SHA256SUMS.txt`。此版本使用临时签名，未经 Apple 公证。如果首次启动受到拦截，确认来源与校验值后，可在「系统设置 → 隐私与安全性」中仅为此应用选择「仍要打开」。[Apple 说明](https://support.apple.com/zh-cn/102445)
