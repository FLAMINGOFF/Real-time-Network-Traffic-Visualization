import AppKit
import Foundation
import QuartzCore

@MainActor enum PacketPresentationWitness {
  static let directory = URL(
    fileURLWithPath: ProcessInfo.processInfo.environment["NETGLOBE_PACKET_PROBE"]!)
  struct Installed {
    let sequence: UInt64
    let flows, routes: Int
    let rate: Float
  }
  static var installed: Installed?
  static func session(_ capture: TerminalCapture) throws {
    // Record the real command locally. The driver publishes only the tcpdump argument list.
    try capture.command.write(
      to: directory.appendingPathComponent("command"), atomically: true, encoding: .utf8)
    try capture.pipe.path.write(
      to: directory.appendingPathComponent("pipe"), atomically: true, encoding: .utf8)
  }
  static func present(_ sample: Installed, foreground: Bool, at media: Double) {
    let row =
      "\(sample.sequence) \(sample.flows) \(sample.routes) \(sample.rate) \(foreground ? 1 : 0) \(media + AppSignposts.wallMinusMedia)\n"
    let file = directory.appendingPathComponent("frames")
    if !FileManager.default.fileExists(atPath: file.path) {
      FileManager.default.createFile(atPath: file.path, contents: nil)
    }
    guard let stream = try? FileHandle(forWritingTo: file) else { return }
    defer { try? stream.close() }
    _ = try? stream.seekToEnd()
    try? stream.write(contentsOf: Data(row.utf8))
  }
}
