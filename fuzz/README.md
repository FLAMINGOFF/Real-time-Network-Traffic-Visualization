# Fuzzing

Run `FUZZ_SECONDS=20 bash scripts/fuzz-smoke.sh` from the repository root for the PR smoke suite. Pass one or more target names to run a subset. The script enters the independent nightly workspace, discovers targets via cargo-fuzz, and limits each input to one second and each process to 2 GiB. Parser targets only consume the supplied input. The engine targets create fresh in-memory state.

The PKTAP and L2 seeds come from the fabricated `synthetic-terminal-http` fixture. The four protocol seeds are the frozen v1 handshake frames. QUIC seeds use the public IETF RFC 9001 and RFC 9369 client Initial vectors. Other seeds are small synthetic DNS, TLS, HTTP, SOCKS, tracker, pcap metadata, archive, JSON and reassembly inputs. No captured device traffic is included.
