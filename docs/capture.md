# Local capture and fixture checks

The macOS capture source opens the system libpcap device `pktap,all` without promiscuous mode. An explicit interface list limits the device when loopback is disabled or specific interfaces are selected. Buffer negotiation starts at 8 MiB and retries at 4 MiB, 2 MiB and 512 KiB. If PKTAP cannot be activated, NetGlobe opens eligible active interfaces separately and installs a fixed IP filter. The capture loop polls those handles round-robin. Interface addresses and selection are refreshed every two seconds.

The decoder accepts PKTAP DLT 149 and LINKTYPE 258, v1 fixed headers and v2 offset-based headers. Ethernet with a single VLAN tag, Darwin NULL, LOOP and raw IPv4/IPv6 feed one bounds-checked decoder. The fragment cache expires entries after 30 seconds and holds up to 4,096 datagrams. Overlapping ranges invalidate that datagram. Snaplen truncation preserves the IP header's declared wire-byte count. Payload bytes are copied only within the bounded TCP/UDP windows. mDNS receives metadata only. The helper reads process/socket metadata with Darwin libproc. The app and helper authenticate using the audit token on each accepted local socket.

## Offline checks

Run `cargo test -p ng-decode -p ng-capture -p ng-proto` on any supported Rust host. The packet tests exercise synthetic PKTAP v1/v2 headers, VLAN, truncated inputs, fragment association and overlap, extension-chain limits, pcap framing and payload windows. The wire tests include four frozen handshake frames.

To curate a classic pcap fixture from a dedicated test account, first record only traffic to a public test destination. Then select the exact pair with `cargo run -p pcapanon -- input.pcap sample.pcap --local 10.0.0.42 --peer 198.51.100.12`. Output is a new LINKTYPE_PKTAP file, with the local address replaced by a documentation address and IP/transport checksums adjusted. Only selected TCP/UDP packets survive. Application bytes, short process names and the peer address can remain in the file. Review the output and process sidecar before adding it to the fixture inventory.

## Measurements awaiting a Mac

Record the OS version, architecture, interface type, actual `pcap_datalink()` value and PKTAP header generation on macOS 14, 15 and 26. Compare a browser and bounded HTTPS transfer against `netstat -ib` and `lsof -nP -i`. Check both directions on Wi-Fi, Ethernet and a VPN. Measure drops and determine whether lo0 produces duplicates before enabling a duplicate filter. The supported layouts above are exercised with synthetic input. Hardware capture accuracy, timing, router-notification latency and signed helper interoperability require these measurements.

Format definitions follow [Apple's PKTAP header](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/net/pktap.h), [libpcap's link type specification](https://www.tcpdump.org/linktypes/LINKTYPE_PKTAP.html) and [Apple's process information structures](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/sys/proc_info.h).
