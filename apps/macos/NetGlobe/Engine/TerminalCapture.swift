import Darwin
import Foundation
import NetGlobeCore

/// A single session may have one foreground, user-approved Terminal producer.
struct TerminalCapture: Equatable, Sendable {
  let pipe: URL

  init() throws {
    var pattern = FileManager.default.temporaryDirectory.appendingPathComponent(
      "netglobe-capture.XXXXXX"
    ).path.utf8CString
    guard
      let directory = pattern.withUnsafeMutableBufferPointer({ buffer -> URL? in
        guard let path = mkdtemp(buffer.baseAddress!) else { return nil }
        return URL(fileURLWithFileSystemRepresentation: path, isDirectory: true, relativeTo: nil)
      })
    else { throw POSIXError(.EIO) }
    pipe = directory.appendingPathComponent("packets")
    guard mkfifo(pipe.path, 0o600) == 0 else {
      let code = POSIXErrorCode(rawValue: errno) ?? .EIO
      _ = rmdir(directory.path)
      throw POSIXError(code)
    }
  }

  var command: String {
    // The system capture utility writes to an anonymous pipe. Only the ordinary
    // user's shell opens the FIFO. Quote every character in the session path.
    let path = "'" + pipe.path.replacingOccurrences(of: "'", with: "'\\''") + "'"
    return "/bin/test -p " + path
      + " && /usr/bin/sudo /usr/sbin/tcpdump -n -p -U --immediate-mode -i pktap,all -s \(ng_capture_default_snaplen()) -w -"
      + " | { /usr/bin/printf N; /bin/cat; } > " + path
  }

  func remove() {
    // Remove only the two objects we created; never recursively remove replacements.
    _ = unlink(pipe.path)
    _ = rmdir(pipe.deletingLastPathComponent().path)
  }
}
