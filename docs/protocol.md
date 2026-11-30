# Helper protocol v1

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
