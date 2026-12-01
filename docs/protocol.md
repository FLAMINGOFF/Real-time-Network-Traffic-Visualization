# Capture transports

**Terminal capture** runs the GUI as the logged-in user. Choose **Capture with Terminal…**, copy the displayed command into Terminal, and approve macOS's administrator prompt. The system tcpdump captures the default PKTAP interfaces (excluding loopback and tunnels) without promiscuous mode and uses the same 4096-byte per-packet limit as the helper to preserve ordinary TLS ClientHello and 1200-byte QUIC Initial datagrams. It writes these snapshots in classic RAW-IP pcap to standard output. The user's shell relays that anonymous pipe into a fresh FIFO (0600) inside a private session directory (0700). Only the system tcpdump runs through sudo. The GUI ingests records as they arrive, uses the existing payload limits and derives process attribution from the socket table visible to the current user. Short-lived connections or sockets belonging to another account can show an unknown process.

The relay first writes a single ASCII `N` marker. The GUI waits for the pcap header, then reports running, and unlinks the private FIFO after connecting. Control-C in Terminal ends tcpdump. A clean end of the stream stops the session, while a truncated stream or unsupported format reports an error. **Start a new session** generates a new path and command. Cancelling in the GUI drops its reader. Use Control-C in Terminal to stop a producer that is idle. Capture runs without installing a service or changing BPF device permissions.

## Signed helper protocol v1

Before uninstalling a registered service, the signed app opens a dedicated connection, authenticates both peers, exchanges Hello and HelloAck, and sends shutdown reason 2. It waits up to five seconds for the stopping notification or socket closure. An absent service can be unregistered immediately.

The engine connects to the local Unix stream socket and authenticates the helper's root audit token and Developer ID team. The helper checks the app's signed identifier and the admin group of the effective user. Development builds can use the separate dev socket with admin-group and root-peer checks. The production socket requires a ten-character build-time signing team.

Every frame consists of a little-endian 32-bit payload size, an eight-bit kind and three zero bytes, followed by exactly that many bytes of postcard data. Valid sizes are 1 through 4,194,304. Each kind selects the encoded struct, without an extra enum discriminant. StopCapture carries the single byte zero to meet the minimum frame length. Incoming length, flags, kind, direction and trailing bytes are checked.

| Client kind | Message | Helper kind | Message |
| --- | --- | --- | --- |
| 01 | Hello | 81 | HelloAck |
| 02 | StartCapture | 82 | CaptureStarted |
| 03 | StopCapture | 83 | CaptureStopped |
| 04 | SetLoopbackPorts | 84 | PacketBatch |
| 05 | RequestSocketTable | 85 | SocketTable |
| 06 | RequestProcessInfo | 86 | ProcessInfo |
| 07 | Ping | 87 | InterfacesChanged |
| 08 | Shutdown | 88 | Stats |
| | | 89 | Pong |
| | | 8F | Error |

Kind numbers are hexadecimal. Frozen encodings for Hello, HelloAck, Shutdown and Error live under `crates/ng-proto/tests/golden/`. Other message changes require a protocol version increment. Use `cargo test -p ng-proto --test wire` after changing either side.

After Hello/HelloAck, the protocol revision and full build version must both match. On mismatch, the authenticated client sends shutdown reason 1 for upgrade. Successful clients can start capture, receive bounded packet batches and process/socket snapshots, and exchange Ping/Pong. Packet timestamps are microsecond offsets from the batch base. Sequence numbers count attempted deliveries separately for each client. A gap indicates a dropped batch. The daemon shares capture among up to four clients. Each socket has a bounded writer queue and independent reader. Darwin launchd supplies the listening socket in production and the last client disconnect starts a 60-second idle timer.
