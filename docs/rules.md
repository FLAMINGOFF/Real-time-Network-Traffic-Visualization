# Connection signals

Each flow exposes its security score, privacy score, risk level and contributing signal IDs. The engine uses the packet clock in replay and demo. A live session stores the seven-day learning deadline and per-application observations in the local SQLite database. Relearning resets those observations.

| Signal | Observed condition | Weight |
| --- | --- | --- |
| `UNUSUAL_COUNTRY` | A newly observed destination country outside the application baseline and configured home country, after learning | 30, 40 for a rare country, 60 for a watched country |
| `NO_SNI` | A parsed public-destination TLS or QUIC ClientHello has no server name and no ECH extension | 25 |
| `BACKGROUND_PROCESS` | A locally initiated connection belongs to a background process without a launching app or Apple signature | 20 |
| `TRACKER_DOMAIN` | The hostname or a parent domain appears on an enabled local tracker list | 35 privacy |
| `SNI_IP_LITERAL` | The parsed TLS or QUIC server name is an IP literal | 15 |
| `DIRECT_IP` | An unnamed flow has transferred at least 1 KiB over at least three seconds after learning and direct connections are uncommon for the app | 15 |
| `BACKGROUND_UPLOAD` | Five minutes of reported user inactivity coincide with at least 5 MB of uploads by a non-Apple app in the last minute | 30 |
| `HIGH_UPLOAD_RATIO` | At least 10 MB uploaded and at least ten times as many uploaded bytes as downloaded bytes | 15 |
| `NONSTANDARD_PORT` | A TCP or UDP destination port falls outside the common port set and application baseline after learning | 10 |
| `UNSIGNED` | Local signature evaluation reports unsigned code | 15 |
| `ADHOC_SIGNED` | The executable uses an ad hoc signature | 10 |
| `INVALID_SIGNATURE` | Signature verification reports invalid content or a signed process loses its runtime valid flag | 50 |
| `SIGNER_CHANGED` | A trusted application's current, observed Team ID differs from the Team ID recorded when the user trusted it | 50 |
| `EXEC_FROM_TEMP` | The executable runs under a temporary directory, mounted volume, user Downloads or Library/Caches | 20 |
| `NEW_APP` | A new application first appears after learning and its first day has not elapsed | 10 |

On macOS, the running monitor and a live bundled helper verified against the running app’s sealed code are exempt from the unsigned and ad hoc signals only. NetGlobe checks live process identity locally. A process name, bundle identifier or replay sidecar cannot grant this exemption. Invalid signatures, changed signers and behavioral signals are evaluated as usual.

The ordinary security probability is `1 − product(1 − weight/100)`. Apple, App Store and Developer ID identity factors scale that probability. Invalid signatures and changed signers contribute independently. Privacy scoring stays separate. Standard low, medium and high thresholds are 25, 45 and 70. Low sensitivity uses 35, 55 and 80. High sensitivity uses 15, 35 and 60.

Country modifiers cover browser bundle IDs, major CDN ASNs and uncertain locations. A watchlist match overrides the browser and CDN discounts. The baseline records country, ASN, domain, port, and direct-IP observations. The engine recomputes global rarity daily using bytes received and sent during the preceding seven completed UTC days. It compares each country's share of all traffic against one percent and counts distinct applications that contacted that country. Four distinct applications are sufficient to disqualify a country. Days older than the window expire even when a destination remains active.

Live macOS process enrichment performs local code-signing verification on a bounded worker. Its cache keys include device, inode, modification time and size. A full process update receives the result on a later snapshot. Restricted metadata, unavailable user-idle reports and incomplete handshakes can leave individual signals unset. Replay takes identity metadata from the selected fixture's sidecar.

The built-in list contains 300 registrable domains labeled advertising, analytics, social, fingerprinting or telemetry. Each line links to the provider's public disclosure or product documentation. NetGlobe selected 294 exact domains from vendor-authored storage disclosures discovered through IAB Europe's public vendor directory. Six additional domains come from endpoint documentation. The selection excludes general-purpose search, news, shopping and shared hosting domains encountered during review. Category labels are NetGlobe's own. The local check validates ordering, deduplication, source URLs and category values. The Rust test also verifies each rule against the compiled public suffix list. A match identifies a service associated with tracking or telemetry and cannot establish what data an individual connection sent. Local imports accept one domain per line, hosts entries, domain-only Adblock rules and domain exceptions. Explicit exceptions take precedence across enabled lists. The public suffix list bounds suffix matching. Trust scopes cover app, app/domain, domain, ASN, app/country, app/signal and tracker exemptions. An observed signer change suspends affected app trust. The engine deduplicates matching alerts by category, application, primary signal and destination or executable.

Deterministic tests verify all 15 worked examples in the design's rule matrix, including the six-signal unsigned background connection (76/100), a signer change with an independent privacy alert, and ECH suppression. Other cases exercise seven-day calendar boundaries, application counts, learned common ports and newly observed ports. The fixtures describe generated traffic. Accuracy and false-positive rates still require a separately labeled dataset.
