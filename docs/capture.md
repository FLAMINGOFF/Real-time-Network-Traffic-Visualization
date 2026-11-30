# Local capture and fixture checks

The macOS capture source opens the system libpcap device `pktap,all` without promiscuous mode. An explicit interface list limits the device when loopback is disabled or specific interfaces are selected. Buffer negotiation starts at 8 MiB and retries at 4 MiB, 2 MiB and 512 KiB. If PKTAP cannot be activated, NetGlobe opens eligible active interfaces separately and installs a fixed IP filter. The capture loop polls those handles round-robin. Routing-socket notifications trigger interface refreshes, with a two-second rescan as a fallback.

## Display windows

The live view sums current per-flow rates. The five-minute and one-hour views count byte deltas in UTC minute buckets and divide the selected bytes by 300 or 3,600 seconds. Retiring a connection leaves its observed traffic in the window. The current partial minute counts toward the window. Switching views and changing the visible apps do not restart collection. The application sparklines always show the last 60 seconds of live rate samples.

Window history is held in memory for the current engine session. It tracks at most 32,768 app, location, service and endpoint combinations. At capacity it replaces the combination with the oldest activity. Each combination keeps up to 60 nonempty minute buckets. The five-minute display has one-minute resolution.

The decoder accepts PKTAP DLT 149 and LINKTYPE 258, v1 fixed headers and v2 offset-based headers. Ethernet with a single VLAN tag, Darwin NULL, LOOP and raw IPv4/IPv6 feed one bounds-checked decoder. The fragment cache expires entries after 30 seconds and holds up to 4,096 datagrams. Overlapping ranges invalidate that datagram. Snaplen truncation preserves the IP header's declared wire-byte count. Payload bytes are copied only within the bounded TCP/UDP windows. mDNS receives metadata only. The helper reads process/socket metadata with Darwin libproc. The app and helper authenticate using the audit token on each accepted local socket.

## Offline checks

The GitHub Actions workflow **Validate native curl recording** records an HTTP exchange between two loopback sockets on its isolated macOS runner. Its recorder accepts the two test ports, checks the exact application bytes and verifies curl's process ID against the spawned child. The saved PKTAP v1 records retain TCP flags and timing relative to the exchange. They use documentation addresses, normalized TCP sequence numbers, fixed ports and PID 500 for the observed curl process. A Python reader independently validates the packet checksums and reconstructs both HTTP byte streams before invoking CLI replay.

Run `python3 scripts/ci/native-fixture.py verify fixtures/pcap --cli target/debug/netglobe` for the checked-in recording. The same command accepts the directory of an unpacked `sanitized-native-curl-macos-15` or `sanitized-native-curl-macos-26` workflow artifact. The script checks the packet count and SHA-256 against the provenance file. The file also records the runner OS, architecture and attribution method.

The macOS 26.7.2 arm64 recording contains 24 observations of 12 distinct TCP segments. The two copies of each segment arrived 0–13 µs apart. Live capture remembers up to 32 recent outgoing lo0 IP packet fingerprints. A matching incoming observation within 2 ms consumes one entry before fragment or payload processing. The other interfaces and unmatched observations are retained. Raw fixture recording preserves both copies. New recording runs compare the live filter's count with independently paired TCP segments and report the raw device DLT, v1/v2 header counts and direction counts in provenance. [macOS recording run](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46398391258)

Run `cargo test -p ng-decode -p ng-capture -p ng-proto` on any supported Rust host. The packet tests exercise synthetic PKTAP v1/v2 headers, VLAN, truncated inputs, fragment association and overlap, extension-chain limits, pcap framing and payload windows. The wire tests include four frozen handshake frames.

To curate a classic pcap fixture from a dedicated test account, first record only traffic to a public test destination. Then select the exact pair with `cargo run -p pcapanon -- input.pcap sample.pcap --local 10.0.0.42 --peer 198.51.100.12`. Output is a new LINKTYPE_PKTAP file, with the local address replaced by a documentation address and IP/transport checksums adjusted. Only selected TCP/UDP packets survive. Application bytes, short process names and the peer address can remain in the file. Review the output and process sidecar before adding it to the fixture inventory.

## Measurements awaiting a Mac

On the reference Mac, install iperf3 and run `bash scripts/perf-capture.sh`. It captures `lo0` through an optimized dev helper and generates two local TCP transfers at 1 and 5 Gbit/s for 60 seconds each. The script prints actual received throughput, pcap drops, client drops, queue record loss, helper CPU usage and RSS for each transfer. Set `PERF_SECONDS` for a shorter smoke test. Hardware acceptance uses the full duration.

Record the OS version, architecture, interface type, actual `pcap_datalink()` value and PKTAP header generation on macOS 14, 15 and 26. Compare a browser and bounded HTTPS transfer against `netstat -ib` and `lsof -nP -i`. Check both directions on Wi-Fi, Ethernet and a VPN. Measure drops, router-notification latency and signed helper interoperability. Repeat the loopback pairing measurement on the two older OS versions.

Format definitions follow [Apple's PKTAP header](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/net/pktap.h), [libpcap's link type specification](https://www.tcpdump.org/linktypes/LINKTYPE_PKTAP.html) and [Apple's process information structures](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/sys/proc_info.h).
