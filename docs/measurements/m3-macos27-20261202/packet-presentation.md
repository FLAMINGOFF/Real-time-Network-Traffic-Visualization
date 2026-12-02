# Packet to first presented drawable on Apple M3

The observer ran the native NetGlobe window and terminal FIFO as an ordinary user on macOS 27.2. One local process owned a TCP listener and 30 source sockets. Each socket sent a separate HTTP CONNECT request naming an ordinal under `.invalid`. The listener read the request, kept the socket open and made no outbound connection. Kernel capture was restricted to these source ports, destination port, loopback addresses and CONNECT payload. Ordinary non-proxy loopback connections have no globe route in this version.

The relay read each captured packet’s kernel timestamp, identified the pre-bound source port and forwarded the original bytes to NetGlobe. The stock engine registered the listening process and produced a local proxy route. The observer recorded the included flow count only after the production view had uploaded every route from that sequence. It then associated that same installed sequence with Metal’s `CAMetalDrawable.presentedTime`, converted to Unix time using the production launch clock calibration. The join uses the first rendered count that includes each ordinal. All runs start from a visible zero-flow baseline. Every connection remains open during sampling, and the observed flow count increases monotonically to 30. A frame containing multiple new flows supplies the same presentation time for each corresponding input packet.

| Terminal input on this Mac | Matched packets | GPU window | Nearest-rank p95 | Target ≤ 300 ms |
| --- | ---: | --- | ---: | --- |
| Classic pcap on `lo0`, `DLT_NULL`, tcpdump `-U` | 30/30 | Active, key, visible | 1215.708 ms | Fail |
| Same app, capture and sockets with tcpdump `--immediate-mode` | 30/30 | Active, key, visible | 240.351 ms | Pass |
| Apple PKTAP, default `-U`, first run | 30/30 | Active, key, visible | 1063.564 ms | Fail |
| Apple PKTAP, `--immediate-mode` | 30/30 | Active, key, visible | 239.647 ms | Pass |
| Apple PKTAP, default `-U`, repeat | 30/30 | Active, key, visible | 1169.034 ms | Fail |
| Apple PKTAP, final app-generated command at `7c843c6` | 30/30 | Active, key, visible | 254.677 ms | Pass |

Both classic-pcap runs used the same instrumented Release observer and the cached legacy terminal reader. The renderer, terminal client and app polling sources are byte-identical to the public 0.0.2 tag before observer instrumentation. The native static archive SHA-256 is recorded with each run. Its original build commit was not recorded, so the evidence identifies the two runs by the observed executable and archive digests. Cold launch has a separate public-download measurement. The local HTTP requests are controlled business traffic, and the timestamps come from real kernel capture and real window presentation.

The [classic input](packet-presentation.json.gz) and [classic immediate delivery](packet-presentation-classic-immediate.json.gz) reports include the raw packet timestamps, frame sequence, included flow count, and first-drawable timestamp used for each sample. Application port numbers, process IDs, IP addresses, HTTP requests and process names are omitted.

## Apple PKTAP

The first three PKTAP runs used the same native Release observer and the same Release Rust archive built from capture commit `a0d4f9206bb571cdacc61ca8280393ca502cdad3`. Each stream was Apple pcapng. Its interface description identified link type 0 (BSD loopback) with 1,000,000 timestamp ticks per second. Every controlled CONNECT produced two kernel copies and carried an Apple process option. The report pairs each connection once using the earliest matching captured timestamp.

The two default runs measured kernel-to-relay p95 of 897.225 and 950.877 ms. The immediate-delivery run measured 0.939 ms for this segment. Each end-to-end percentile in the table comes directly from 30 paired kernel and drawable timestamps. Batching allowed multiple packets to share a drawable. The observer kept the FIFO open until the final presented sequence, even if the counted tcpdump had already exited. In the repeat and immediate runs, the stock launch signpost verified a first drawable from a fresh empty store before starting capture, and the observer's process was confirmed frontmost.

The [default traces](packet-presentation-pktap.json.gz), [repeat default traces](packet-presentation-pktap-repeat.json.gz) and [immediate traces](packet-presentation-pktap-immediate.json.gz) contain the relay timestamps, copy counts and process-option observations. The test's TCP filter and finite count constrain the measurement to traffic owned by the harness.

The final run rebuilt the Release framework from the detached production command commit `7c843c68832af504fdca4c4ef496aabcd407cefc`. Its static archive was byte-identical to the initial one. The native observer obtained the command directly from `TerminalCapture.command` and verified each tcpdump argument before collecting any sample. All 30 requests had two loopback observations with Apple process metadata. The program measured 254.677 ms end to end at p95. The two immediate-delivery runs measured 239.647–254.677 ms. The two default runs measured 1063.564–1169.034 ms. The [production trace](packet-presentation-pktap-production.json.gz) includes the exact verified command. The [build and sample manifest](packet-presentation-pktap-builds.json) identifies both Swift trees, Metal libraries, Rust archives and individual JSON digests.

The six traces use lossless gzip. In the manifest, `reportSHA256` covers the original JSON bytes and `gzipSHA256` covers the archived file. To recompute the production p95 directly from its timestamp pairs, run this command at the repository root.

```sh
python3 scripts/acceptance/measure-packet-presentation.py --summarize \
  docs/measurements/m3-macos27-20261202/packet-presentation-pktap-production.json.gz
```

## Reproduction

Prepare a release XCFramework and helper, with the generated map assets in the checkout used by `--components-from`. For the PKTAP engine, use a clean checkout of the recorded capture commit and build its Release XCFramework using `CONFIGURATION=Release bash scripts/build-xcframework.sh`. Run these commands from the acceptance branch on a macOS M3 desktop, using new output paths.

```sh
python3 scripts/acceptance/build-packet-probe.py build/packet-observer \
  --components-from . --native-from /path/to/pinned-capture-checkout
python3 scripts/acceptance/measure-packet-presentation.py \
  build/packet-observer/DerivedData/Build/Products/Release/NetGlobe.app \
  build/packet-default.json.gz --pktap
python3 scripts/acceptance/measure-packet-presentation.py \
  build/packet-observer/DerivedData/Build/Products/Release/NetGlobe.app \
  build/packet-immediate.json.gz --pktap --immediate --verify-command
```

Use capture commit `7c843c68832af504fdca4c4ef496aabcd407cefc` for the final verified command. The two captures differ only in tcpdump's delivery setting. The additional observer option checks the app-generated argument list. The PKTAP observer requests the operating system’s administrator prompt for the bounded, filtered capture. The application, renderer, test traffic and pairing process run as the ordinary user. For a legacy classic-pcap diagnostic run, omit `--pktap` and use a legacy native framework.
