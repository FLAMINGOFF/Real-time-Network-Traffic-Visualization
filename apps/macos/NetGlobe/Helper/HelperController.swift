import Foundation
import NetGlobeCore
import ServiceManagement

@MainActor @Observable
final class HelperController {
  static let plist = "io.github.flamingoff.netglobe.helper.plist"
  @ObservationIgnored private lazy var service = SMAppService.daemon(
    plistName: HelperController.plist)
  var status = SMAppService.Status.notRegistered
  var issue: String?
  var busy = false
  var canAuthenticate: Bool { ng_helper_team_configured() }

  var packaged: Bool {
    FileManager.default.isExecutableFile(
      atPath: Bundle.main.bundleURL
        .appendingPathComponent("Contents/MacOS/netglobe-helper").path)
      && FileManager.default.fileExists(
        atPath: Bundle.main.bundleURL
          .appendingPathComponent("Contents/Library/LaunchDaemons/" + Self.plist).path)
  }

  var label: String {
    if !canAuthenticate { return String(localized: "Use Terminal capture with this build") }
    return switch status {
    case .enabled: String(localized: "Enabled")
    case .requiresApproval: String(localized: "Approval required")
    case .notFound: String(localized: "Component not found")
    case .notRegistered: String(localized: "Not installed")
    @unknown default: String(localized: "Unknown")
    }
  }

  func refresh() { status = service.status }

  func register() {
    guard canAuthenticate else {
      issue = String(localized: "Use Terminal capture with this build")
      return
    }
    guard packaged else {
      issue = String(localized: "This build does not contain the capture component.")
      return
    }
    issue = nil
    do { try service.register() } catch { issue = error.localizedDescription }
    refresh()
  }

  func removeService(client: EngineClient, openSession: Bool) async throws {
    busy = true
    defer {
      busy = false
      refresh()
    }
    refresh()
    if status == .notRegistered || status == .notFound { return }
    if status == .enabled {
      if openSession { try await client.open(.helper) }
      _ = try await client.commandResult("helper.shutdown_uninstall", data: Data("{}".utf8))
    }
    try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
      service.unregister { @Sendable error in
        if let error { continuation.resume(throwing: error) } else { continuation.resume() }
      }
    }
  }

  func settings() { SMAppService.openSystemSettingsLoginItems() }
}
