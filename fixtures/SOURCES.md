# Fixture sources

| Fixture | Source | License | Expected behavior |
| --- | --- | --- | --- |
| `pcap/terminal-loopback-http.pcap`, `.procs.json`, `.provenance.json` | Recorded on a hosted macOS 26.7.2 arm64 runner. The recorder matched the spawned curl PID against PKTAP and the local HTTP server verified the client port and request. [Workflow run and recording source](https://github.com/FLAMINGOFF/Real-time-Network-Traffic-Visualization/actions/runs/46398391258) | Apache-2.0 | 24 normalized PKTAP packets form one HTTP exchange with `fixture.example`, attributed to `/usr/bin/curl`. |
| `pcap/synthetic-terminal-http.pcap` and `.procs.json` | Generated locally by `pcap/generate-synthetic-http.py` from documentation addresses, fabricated process metadata, and a hand-written HTTP request | Apache-2.0 | Five PKTAP records form one TCP flow. The split request yields `fixture.example`. PID 500 groups as `path:/usr/bin/curl` and its parent resolves to Terminal. |
| `geo/GeoIP2-City-Test.mmdb`, `geo/GeoIP2-Country-Test.mmdb`, `geo/GeoLite2-ASN-Test.mmdb` | [MaxMind-DB at 5c972a8](https://github.com/maxmind/MaxMind-DB/tree/5c972a8a85df5557c122f79d6e172c7a5cfe93c5/test-data) | MIT, see `geo/LICENSE-MaxMind` | City and country fixtures identify 2001:218::1 as Japan. The ASN fixture assigns 1.0.0.1 to AS15169. |

Run `python3 fixtures/pcap/generate-synthetic-http.py` to reproduce the bytes. This fixture has no recording OS or observed process-attribution ground truth. The expected handshake RTT is 20 ms. The fixture uses 120 bytes of outgoing TCP/IP headers plus the request, and 80 bytes of incoming TCP/IP headers.

Real-host recordings require anonymization and separate, independently checked attribution metadata.

The native curl fixture uses documentation addresses, normalized PIDs, timestamps, TCP ports and sequence numbers. To verify the checked-in capture, run `python3 scripts/ci/native-fixture.py verify fixtures/pcap --cli target/debug/netglobe` after building the CLI. The verifier checks the IP and TCP checksums, both HTTP byte streams and CLI attribution. The published capture's SHA-256 is `c2e873bf729e009fb0b5a63c9b78c688e5d812d3947552a1453f2aac59563201`.

The synthetic capture has a checked-in per-second frame summary, an ABI byte hash with zeroed padding, and independently specified TCP attribution. Run `cargo test -p ng-ffi --lib replay_matches_golden` to compare them. To refresh the frame summary after a reviewed change, set `UPDATE_GOLDEN=1` for that test and inspect the resulting diff. The attribution file is maintained separately.

## Generated scenario captures

Run `python3 fixtures/pcap/generate-scenarios.py` to regenerate the following files. They were generated on 2026-11-30 from constructed packets, process records and independent flow expectations. They have no recording OS. The generator never opens a network interface. Project-generated material uses Apache-2.0. The protected QUIC bytes retain the source notices listed in [the test-vector documentation](../crates/ng-parse/tests/vectors/README.md).

| Synthetic capture | Packet and identity evidence |
| --- | --- |
| `synthetic-safari-browse` | Two PKTAP flows belong to a fabricated WebKit process with Safari as its responsible process. DNS supplies an initial address mapping and a split ClientHello supplies the SNI. |
| `synthetic-chrome-quic` | Chrome is assigned by fixture metadata. The RFC 9001 v1 and RFC 9369 v2 client Initial datagrams both contain `example.com`. |
| `synthetic-background-update` | One nsurlsessiond record carries an effective process identifier for a fictional updater. A second connection retains the daemon identity. |
| `synthetic-vpn-utun` | A Safari connection uses utun7. The tunnel application's UDP transport uses en0. |
| `synthetic-local-proxy` | A fictitious socket-table listener accepts loopback CONNECT and SOCKS5 requests. Proxy-owned physical flows match the requested addresses and ports. |
| `synthetic-vm-nat` | One guest flow traverses bridge100. Source-NAT copies traverse en0. The two inspector rows each contain 83 bytes and contribute 83 bytes together to aggregate egress. |
| `synthetic-ipv6-fragments` | Two IPv6 fragments carry a hop-by-hop extension header and one UDP datagram. The second fragment inherits the ports of the first. |
| `synthetic-ech-and-pq` | A split synthetic ClientHello carries an ECH outer extension and a 1,216-byte opaque X25519MLKEM768 key share. Distinct DNS and outer names exercise display priority. |
| `synthetic-rules-synthetic` | Fabricated process signatures, TCP/UDP packets and the checked-in MaxMind country database exercise all 15 signals. Short packet snapshots retain accurate wire lengths for large upload counters. The public test IP is taken from MaxMind's database fixture. |
| `synthetic-rules-synthetic.seed` | A historical packet and process record establish an earlier trusted signer. The test harness advances through the learning interval and applies an explicit idle duration before the four-second rule exercise. |

The rule prelude is selected only by the Rust test harness. The desktop app and CLI never accept trust or inactivity settings from a user-supplied pcap sidecar. Run `cargo test -p ng-engine --test replay` to verify inspection data, byte attribution, path flags and the rule set. A synthetic scenario demonstrates deterministic behavior under its specified inputs. Real-host evidence is listed separately above.
