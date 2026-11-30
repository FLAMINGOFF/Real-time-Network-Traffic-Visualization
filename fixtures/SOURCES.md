# Fixture sources

| Fixture | Source | License | Expected behavior |
| --- | --- | --- | --- |
| `pcap/synthetic-terminal-http.pcap` and `.procs.json` | Generated locally by `pcap/generate-synthetic-http.py` from documentation addresses, fabricated process metadata, and a hand-written HTTP request | Apache-2.0 | Five PKTAP records form one TCP flow. The split request yields `fixture.example`. PID 500 groups as `path:/usr/bin/curl` and its parent resolves to Terminal. |

Run `python3 fixtures/pcap/generate-synthetic-http.py` to reproduce the bytes. This fixture has no recording OS or observed process-attribution ground truth. The expected handshake RTT is 20 ms. The fixture uses 120 bytes of outgoing TCP/IP headers plus the request, and 80 bytes of incoming TCP/IP headers.

Real-host recordings require anonymization and separate, independently checked attribution metadata.
