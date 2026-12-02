# Packet to first presented drawable on Apple M3

The observer ran the native NetGlobe window and terminal FIFO as an ordinary user on macOS 27.2. One local process owned a TCP listener and 30 source sockets. Each socket sent a separate HTTP CONNECT request naming an ordinal under `.invalid`. The listener read the request, kept the socket open and made no outbound connection. Kernel capture was restricted to these source ports, destination port, loopback addresses and CONNECT payload. Ordinary non-proxy loopback connections have no globe route in this version.

The relay read each captured packet’s kernel timestamp, identified the pre-bound source port and forwarded the original bytes to NetGlobe. The stock engine registered the listening process and produced a local proxy route. The observer recorded the included flow count only after the production view had uploaded every route from that sequence. It then associated that same installed sequence with Metal’s `CAMetalDrawable.presentedTime`, converted to Unix time using the production launch clock calibration. The join uses the first rendered count that includes each ordinal. All runs start from a visible zero-flow baseline. Every connection remains open during sampling, and the observed flow count increases monotonically to 30. A frame containing multiple new flows supplies the same presentation time for each corresponding input packet.

| Terminal input on this Mac | Matched packets | GPU window | Nearest-rank p95 | Target ≤ 300 ms |
| --- | ---: | --- | ---: | --- |
| Classic pcap on `lo0`, `DLT_NULL`, tcpdump `-U` | 30/30 | Active, key, visible | 1215.708 ms | Fail |
| Same app, capture and sockets with tcpdump `--immediate-mode` | 30/30 | Active, key, visible | 240.351 ms | Pass |

Both classic-pcap runs used the same instrumented Release observer and the cached legacy terminal reader. The renderer, terminal client and app polling sources are byte-identical to the public 0.0.2 tag before observer instrumentation. The native static archive SHA-256 is recorded with each run. Its original build commit was not recorded, so the evidence identifies the two runs by the observed executable and archive digests. Cold launch has a separate public-download measurement. The local HTTP requests are controlled business traffic, and the timestamps come from real kernel capture and real window presentation.

The [classic input](packet-presentation.json) and [classic immediate delivery](packet-presentation-classic-immediate.json) reports include the raw packet timestamps, frame sequence, included flow count, and first-drawable timestamp used for each sample. Application port numbers, process IDs, IP addresses, HTTP requests and process names are omitted.

## Reproduction

Prepare a release XCFramework and helper, with the generated map assets in the checkout used by `--components-from`. For the PKTAP engine, use a clean checkout of the recorded capture commit and build its Release XCFramework using `CONFIGURATION=Release bash scripts/build-xcframework.sh`. Run these commands from the acceptance branch on a macOS M3 desktop, using new output paths.

```sh
python3 scripts/acceptance/build-packet-probe.py build/packet-observer \
  --components-from . --native-from /path/to/pinned-capture-checkout
python3 scripts/acceptance/measure-packet-presentation.py \
  build/packet-observer/DerivedData/Build/Products/Release/NetGlobe.app \
  build/packet-default.json --pktap
python3 scripts/acceptance/measure-packet-presentation.py \
  build/packet-observer/DerivedData/Build/Products/Release/NetGlobe.app \
  build/packet-immediate.json --pktap --immediate
```

The two invocations differ only in tcpdump's delivery setting. The PKTAP observer requests the operating system’s administrator prompt for the bounded, filtered capture. The application, renderer, test traffic and pairing process run as the ordinary user. For a legacy classic-pcap diagnostic run, omit `--pktap` and use a legacy native framework.
