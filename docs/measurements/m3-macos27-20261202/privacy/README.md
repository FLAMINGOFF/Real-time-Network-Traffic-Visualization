# Retention, clearing and diagnostics on Apple M3

On December 2, 2026, the M3 ran the production storage commands and diagnostics exporter as an ordinary macOS 27.2 user. The driver created a new temporary SQLite directory and read only its own unified log. The engine processed five packets from the checked-in synthetic HTTP fixture. The host account, app preferences and Keychain supplied no input.

| Operation | Positive control | Observed result |
| --- | --- | --- |
| Set retention to zero | One stored flow, one minute bucket, and the fixture's expected hostname and remote IPv4 address | Both history counts fell to zero immediately. The saved setting remained zero after restarting the engine. Replaying five more packets produced zero historical flows and zero minute buckets. |
| Clear recorded data | All eight recording tables and four metadata entries beyond the schema version were populated | The same `data.clear_all` command used by Preferences cleared every count. Reopening the store yielded zero rows in all eight tables and zero extra metadata entries. |
| Export diagnostics | Five planted values were independently observed in the source log, along with an allowed `engine.open` event. The source preferences held a custom interface name. | The ZIP contained exactly four expected files. All five markers were absent from each member and its filename. One allowed event and the original five-packet counter survived. |

The fixture and normal engine commands supplied connection history, minute buckets, apps and preferences. The driver inserted positive-control rows directly into the temporary SQLite tables for alerts, trust rules, learned baselines, identity cache and tracker lists. The diagnostic exporter was compiled from the source at the commit recorded in the report, using Xcode 16.2 and the native library whose digest is in that report. Its inputs were the engine's real diagnostic counters from the fixture and its recording preferences. The injected strings cover an IPv4 address, an IPv6 address, a hostname, an interface name and a fake credential.

For a repeat run, build the project's native framework and populate Cargo's locked dependencies. Run the following from the repository root as an ordinary macOS user. Choose a new report directory each time.

```sh
make xcframework
cargo fetch --locked
python3 scripts/acceptance/measure-privacy.py build/privacy-evidence
```

The M3 also exercised the real Preferences dialog in a fresh app preference directory. After selecting the in-memory synthetic demo, Cancel dismissed the confirmation sheet without a cleared status. Confirm produced the “Recorded data cleared.” status. The app was extracted from the digest-verified 0.0.2 public archive, assigned a unique bundle identifier and re-signed ad hoc so an existing session could keep running. The test runner recorded one pass, zero failures and zero skips. [Observed UI actions and archive identity](clear-dialog.json)

To reproduce, use a verified public ZIP, its SHA-256 from the release manifest, and a new output directory. Run `scripts/acceptance/public-clear-ui/run.sh public-release.zip expected-sha256 build/clear-ui` on a Mac with a visible desktop. The script retains the native result bundle in the output directory.

A fresh macOS login and removal of a deliberately saved Keychain test credential remain manual items. The fake credential in this run was a log canary. The report records application-visible SQLite counts and the logical clear operation.

The [measurement JSON](results.json) contains the pre-clear, immediate and reopened counts, source hashes, member hashes and the ZIP digest. The [original synthetic ZIP](synthetic-diagnostics.zip) contains the four exported members.
