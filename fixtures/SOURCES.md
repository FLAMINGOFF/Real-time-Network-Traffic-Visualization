# Fixture sources

| Fixture | Source | License | Expected behavior |
| --- | --- | --- | --- |
| `pcap/synthetic-terminal-http.pcap` and `.procs.json` | Generated locally by `pcap/generate-synthetic-http.py` from documentation addresses, fabricated process metadata, and a hand-written HTTP request | Apache-2.0 | Five PKTAP records form one TCP flow. The split request yields `fixture.example`. PID 500 groups as `path:/usr/bin/curl` and its parent resolves to Terminal. |
| `geo/GeoIP2-City-Test.mmdb`, `geo/GeoIP2-Country-Test.mmdb`, `geo/GeoLite2-ASN-Test.mmdb` | [MaxMind-DB at 5c972a8](https://github.com/maxmind/MaxMind-DB/tree/5c972a8a85df5557c122f79d6e172c7a5cfe93c5/test-data) | MIT, see `geo/LICENSE-MaxMind` | City and country fixtures identify 2001:218::1 as Japan. The ASN fixture assigns 1.0.0.1 to AS15169. |

Run `python3 fixtures/pcap/generate-synthetic-http.py` to reproduce the bytes. This fixture has no recording OS or observed process-attribution ground truth. The expected handshake RTT is 20 ms. The fixture uses 120 bytes of outgoing TCP/IP headers plus the request, and 80 bytes of incoming TCP/IP headers.

Real-host recordings require anonymization and separate, independently checked attribution metadata.

The synthetic capture has a checked-in per-second frame summary, an ABI byte hash with zeroed padding, and independently specified TCP attribution. Run `cargo test -p ng-ffi --lib replay_matches_golden` to compare them. To refresh the frame summary after a reviewed change, set `UPDATE_GOLDEN=1` for that test and inspect the resulting diff. The attribution file is maintained separately.
