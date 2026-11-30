# Connection signals

NetGlobe evaluates signals from observed connection metadata. A missing observation leaves its signal unset. The flow record carries signal IDs in `reasons`, a security `score`, and a separate `privacyScore`.

| Signal | Evidence | Weight |
| --- | --- | --- |
| `NO_SNI` | A parsed ClientHello has no server name and no ECH extension on a public destination | 25 |
| `SNI_IP_LITERAL` | A parsed TLS or QUIC server name is an IP literal | 15 |
| `BACKGROUND_PROCESS` | A locally initiated connection belongs to an identified background process, without an identified launching app or Apple signing status | 20 |
| `UNUSUAL_COUNTRY` | The offline database places the destination in a user-selected watchlist country after the learning period | 60 |
| `HIGH_UPLOAD_RATIO` | At least 10 MB uploaded and at least ten times as many uploaded bytes as downloaded bytes | 15 |
| `TRACKER_DOMAIN` | The observed host or a parent domain matches an enabled local list. Host-label boundaries and explicit exceptions apply | 35 privacy |

Security weights combine using `100 × (1 − product(1 − weight / 100))`. Standard low, medium and high thresholds are 25, 45 and 70; the low-sensitivity thresholds are 35, 55 and 80, and high-sensitivity thresholds are 15, 35 and 60. Privacy matches produce their own alert category.

The built-in list is a small starter set. Local imports accept one domain per line, hosts entries, domain-only Adblock rules and domain exceptions. Lookup uses the public suffix list to stop at the registrable domain. Application, application/domain, domain, ASN, country, signal and tracker allow-list trust scopes affect their corresponding signals. Acknowledging or muting an alert leaves the observed flow available for inspection.

The generated replay and demo tests exercise HTTP attribution, the tracker signal, trust, and the display filter. The full design's baseline learning, code-signing enrichment and notification thresholds also require platform measurements and independent labeled traffic.
