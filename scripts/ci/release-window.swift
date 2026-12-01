import AppKit
import CoreGraphics
import Darwin
import Foundation

@main
struct ReleaseSmoke {
  @MainActor
  static func main() async throws {
    let url = URL(fileURLWithPath: CommandLine.arguments[1]).standardizedFileURL
    let testHome = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
    let configuration = NSWorkspace.OpenConfiguration()
    let requested = CommandLine.arguments[3]
    let cpu: cpu_type_t = requested == "arm64" ? CPU_TYPE_ARM64 : CPU_TYPE_X86_64
    configuration.architecture = cpu
    configuration.activates = false
    configuration.addsToRecentItems = false
    configuration.createsNewApplicationInstance = true
    configuration.promptsUserIfNeeded = false
    configuration.environment = ["CFFIXED_USER_HOME": testHome.path]
    configuration.arguments = [
      "-capture.preferLocal", "NO", "-NGSource", "synthetic:demo",
      "-onboarding.completed", "YES", "-ui.menuBar", "NO",
      "-ApplePersistenceIgnoreState", "YES",
    ]
    let launched: NSRunningApplication = try await withCheckedThrowingContinuation { result in
      NSWorkspace.shared.openApplication(at: url, configuration: configuration) { @Sendable app, error in
        if let app {
          result.resume(returning: app)
        } else {
          result.resume(throwing: error ?? CocoaError(.executableNotLoadable))
        }
      }
    }
    guard let launchedURL = launched.bundleURL,
      launchedURL.resolvingSymlinksInPath() == url.resolvingSymlinksInPath()
    else {
      fputs("Launch Services returned a different application.\n", stderr)
      exit(1)
    }
    let pid = launched.processIdentifier
    var matched: CGRect?
    for _ in 0..<100 {
      if launched.isTerminated { break }
      let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
      if let windows = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] {
        for item in windows where (item[kCGWindowOwnerPID as String] as? Int32) == pid {
          guard item[kCGWindowLayer as String] as? Int == 0,
            let bounds = item[kCGWindowBounds as String] as? NSDictionary,
            let rect = CGRect(dictionaryRepresentation: bounds),
            rect.width >= 990, rect.height >= 630
          else { continue }
          matched = rect
        }
      }
      if matched != nil {
        try await Task.sleep(for: .seconds(2))
        break
      }
      try await Task.sleep(for: .milliseconds(200))
    }
    let correctArchitecture = launched.executableArchitecture == Int(cpu)
    let healthy = matched != nil && correctArchitecture && !launched.isTerminated
    print(
      "Requested architecture: \(requested), observed CPU type: \(launched.executableArchitecture), matches: \(correctArchitecture)"
    )
    if !launched.isTerminated {
      _ = launched.terminate()
      for _ in 0..<50 {
        if launched.isTerminated { break }
        try await Task.sleep(for: .milliseconds(100))
      }
      if !launched.isTerminated { _ = launched.forceTerminate() }
    }
    for _ in 0..<30 {
      if launched.isTerminated { break }
      try await Task.sleep(for: .milliseconds(100))
    }
    if let rect = matched {
      print(
        "Observed scoped Release process and its normal app window, \(Int(rect.width))×\(Int(rect.height)); capture.preferLocal=NO."
      )
    }
    print("Launched test instance terminated: \(launched.isTerminated)")
    guard healthy && launched.isTerminated else { exit(1) }
  }
}
