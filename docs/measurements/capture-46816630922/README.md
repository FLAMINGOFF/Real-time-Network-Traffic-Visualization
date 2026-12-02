# Root-process attribution on two hosted Macs

The `system_pktap_attributes_an_exited_loopback_curl` test and its capture driver ran against commit `7c843c68832af504fdca4c4ef496aabcd407cefc`. Both arm64 hosts independently verified that the short-lived curl processes had UID 0. Each emitted four controlled loopback SYN observations across two connections. After the processes exited, the ordinary-user engine matched both flows to their original PID and kernel command name while the FIFO was still open. Each pcapng stream was 852 bytes. The retained JSON contains only aggregate observations.

| Host | Original artifact JSON SHA-256 | Raw data | Native CI job |
| --- | --- | --- | --- |
| macOS 15.8.2 | `89a3beed73f4c9292d0632c1158e366d2bd0acd51466c62ff3a2d5131a8ad11c` | [JSON](macos15-root-curl.json) | [macOS 15](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46816630922/job/143239771299) |
| macOS 26.7.2 | `cca836b52d6ac0fd12b9c3b89f125c664931d68ccac4f550fb06be4270c2f31a` | [JSON](macos26-root-curl.json) | [macOS 26](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46816630922/job/143239771178) |

The ten-minute browser, App Store and terminal workload on an active VPN has a separate acceptance procedure. [Capture PR](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/pull/21)
