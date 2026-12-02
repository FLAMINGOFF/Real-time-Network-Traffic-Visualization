import AppKit
import CoreGraphics

@MainActor final class ApplicationMonitor: NSObject {
  private weak var model: Workspace?
  private var pending: Task<Void, Never>?
  private var center: NotificationCenter?

  func start(_ model: Workspace) {
    stop()
    self.model = model
    let center = NSWorkspace.shared.notificationCenter
    self.center = center
    for name in [
      NSWorkspace.didLaunchApplicationNotification, NSWorkspace.didTerminateApplicationNotification,
      NSWorkspace.didActivateApplicationNotification,
    ] {
      center.addObserver(self, selector: #selector(appsChanged(_:)), name: name, object: nil)
    }
    publish()
    idle()
  }
  func stop() {
    center?.removeObserver(self)
    center = nil
    pending?.cancel()
    pending = nil
    model = nil
  }
  @objc nonisolated private func appsChanged(_ notification: Notification) {
    Task { @MainActor in
      pending?.cancel()
      pending = Task {
        do { try await Task.sleep(for: .milliseconds(250)) } catch { return }
        publish()
      }
    }
  }
  private func publish() {
    guard let model, model.source.localCapture else { return }
    let apps: [[String: Any]] = NSWorkspace.shared.runningApplications.compactMap { app in
      guard app.processIdentifier > 0 else { return nil }
      let policy: String
      switch app.activationPolicy {
      case .regular: policy = "regular"
      case .accessory: policy = "accessory"
      case .prohibited: policy = "prohibited"
      @unknown default: return nil
      }
      return ["pid": app.processIdentifier, "activationPolicy": policy]
    }
    model.send("ui.running_apps", ["apps": apps])
  }
  func idle() {
    guard let model, model.source.localCapture, let type = CGEventType(rawValue: UInt32.max) else {
      return
    }
    let value = CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: type)
    if value.isFinite { model.send("ui.user_idle", ["idleS": Int(max(0, min(value, 31_536_000)))]) }
  }
}
