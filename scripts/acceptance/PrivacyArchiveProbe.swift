import Foundation
import OSLog

@main
struct PrivacyArchiveProbe {
  static func main() throws {
    let work = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
    let stats = try JSONDecoder().decode(
      DiagnosticStats.self, from: Data(contentsOf: work.appendingPathComponent("stats.json")))
    var settings = try JSONDecoder().decode(
      EngineClient.Settings.self,
      from: Data(contentsOf: work.appendingPathComponent("settings.json")))
    // This preference can reveal a custom interface name and is excluded by the export projection.
    settings.interfaces = .only(["canary-interface"])
    let source = Logger(subsystem: "io.github.flamingoff.netglobe", category: "engine")
    source.notice("engine.open")
    let canaries = [
      "203.0.113.9", "2001:db8::cafe", "fixture.example", "canary-interface",
      "FAKE-NETGLOBE-CREDENTIAL-7BC924",
    ]
    for marker in canaries { source.notice("excluded \(marker, privacy: .public)") }
    // Check the source log contains every deliberate marker. An empty input cannot pass the audit.
    let predicate = NSPredicate(
      format: "subsystem == %@ AND category == %@", "io.github.flamingoff.netglobe", "engine")
    let deadline = Date().addingTimeInterval(8)
    var messages = Set<String>()
    repeat {
      let log = try OSLogStore(scope: .currentProcessIdentifier)
      let since = log.position(date: Date().addingTimeInterval(-60))
      messages = Set(
        try log.getEntries(at: since, matching: predicate)
          .compactMap { ($0 as? OSLogEntryLog)?.composedMessage })
      if messages.contains("engine.open")
        && canaries.allSatisfy({ messages.contains("excluded " + $0) })
      {
        break
      }
      Thread.sleep(forTimeInterval: 0.2)
    } while Date() < deadline
    guard messages.contains("engine.open"),
      canaries.allSatisfy({ messages.contains("excluded " + $0) })
    else {
      throw CocoaError(
        .fileReadUnknown,
        userInfo: [NSLocalizedDescriptionKey: "Synthetic log positive controls missing"])
    }
    try DiagnosticArchive.write(
      to: work.appendingPathComponent("diagnostics.zip"), stats: stats, settings: settings)
    let evidence: [String: Any] = [
      "sourceLogCanariesObserved": canaries.count, "sourceAllowedEventObserved": true,
      "customInterfacePresentInSourceSettings": settings.interfaces == .only(["canary-interface"]),
    ]
    try JSONSerialization.data(withJSONObject: evidence, options: [.sortedKeys]).write(
      to: work.appendingPathComponent("source-log.json"))
  }
}
