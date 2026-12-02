import Foundation
import UserNotifications

struct NotificationBudget: Codable {
  var deliveries: [Date] = []
  var pending = 0

  mutating func hasRoom(at now: Date) -> Bool {
    deliveries.removeAll { now.timeIntervalSince($0) >= 86_400 }
    return deliveries.count < 20 && deliveries.filter { now.timeIntervalSince($0) < 600 }.count < 3
  }
}

@MainActor @Observable final class NotificationManager: NSObject, UNUserNotificationCenterDelegate {
  var enabled = UserDefaults.standard.bool(forKey: "notifications.enabled")
  var busy = false
  var issue: String?
  var openMain: (() -> Void)?
  var onOpen: ((UInt64?, Bool) -> Void)?
  private let center: UNUserNotificationCenter
  private var initialized = false
  private var seen: Set<UInt64> = []
  private var epoch = 0
  private var budget: NotificationBudget

  init(center: UNUserNotificationCenter = .current()) {
    self.center = center
    let data = UserDefaults.standard.data(forKey: "notifications.budget") ?? Data()
    budget =
      (try? JSONDecoder().decode(NotificationBudget.self, from: data)) ?? NotificationBudget()
    super.init()
    center.delegate = self
  }

  func registerCategories() {
    let view = UNNotificationAction(
      identifier: "view", title: String(localized: "View alert"), options: .foreground)
    let trust = UNNotificationAction(
      identifier: "reviewTrust", title: String(localized: "Trust this app…"), options: .foreground)
    center.setNotificationCategories([
      UNNotificationCategory(
        identifier: "highSecurity", actions: [view, trust], intentIdentifiers: [], options: [])
    ])
  }

  func reset() {
    epoch += 1
    initialized = false
    seen = []
  }

  func setEnabled(_ requested: Bool, client: EngineClient) async {
    guard !busy else { return }
    busy = true
    defer { busy = false }
    issue = nil
    if requested {
      do {
        let granted: Bool = try await withCheckedThrowingContinuation { continuation in
          center.requestAuthorization(options: [.alert, .sound]) { @Sendable granted, error in
            if let error {
              continuation.resume(throwing: error)
            } else {
              continuation.resume(returning: granted)
            }
          }
        }
        guard granted else {
          enabled = false
          UserDefaults.standard.set(false, forKey: "notifications.enabled")
          issue = String(localized: "Allow notifications for NetGlobe in System Settings.")
          return
        }
      } catch {
        issue = error.localizedDescription
        return
      }
    } else {
      center.removeAllPendingNotificationRequests()
      center.removeAllDeliveredNotifications()
      budget.pending = 0
      saveBudget()
    }
    enabled = requested
    UserDefaults.standard.set(requested, forKey: "notifications.enabled")
    reset()
    do {
      let data = try JSONEncoder().encode(["patch": ["notificationsEnabled": requested]])
      _ = try await client.commandResult("settings.set", data: data)
    } catch {
      if requested {
        enabled = false
        UserDefaults.standard.set(false, forKey: "notifications.enabled")
      }
      issue = error.localizedDescription
    }
  }

  func receive(_ rows: [AlertRow]) async {
    guard enabled else { return }
    let eligible = rows.filter {
      $0.category == "security" && $0.risk == "high" && $0.status == "new"
    }
    let ids = Set(eligible.map(\.id))
    guard initialized else {
      seen = ids
      initialized = true
      return
    }
    let fresh = eligible.filter { !seen.contains($0.id) }
    seen.formUnion(ids)
    seen.formIntersection(Set(rows.map(\.id)))
    let currentEpoch = epoch
    let now = Date()
    for alert in fresh.reversed() {
      guard enabled, currentEpoch == epoch else { return }
      if !budget.hasRoom(at: now) {
        budget.pending += 1
        saveBudget()
        continue
      }
      let content = UNMutableNotificationContent()
      content.title = String(localized: "High-risk connection from \(alert.app)")
      content.body = alert.reasons.first.map(signalText) ?? String(localized: "View alert")
      content.categoryIdentifier = "highSecurity"
      content.threadIdentifier = "app-\(alert.appId)"
      content.userInfo = ["alertId": String(alert.id)]
      if await deliver(content, id: "high-\(alert.id)") {
        budget.deliveries.append(now)
        saveBudget()
      }
    }
    if enabled && currentEpoch == epoch && budget.pending > 0 && budget.hasRoom(at: now) {
      let content = UNMutableNotificationContent()
      content.title = String(localized: "\(budget.pending) additional high-risk alerts")
      content.body = String(localized: "Open NetGlobe to review the alerts.")
      content.threadIdentifier = "high-summary"
      if await deliver(content, id: "high-summary") {
        budget.pending = 0
        budget.deliveries.append(now)
        saveBudget()
      }
    }
  }

  private func deliver(_ content: UNMutableNotificationContent, id: String) async -> Bool {
    content.sound = .default
    do {
      let request = UNNotificationRequest(identifier: id, content: content, trigger: nil)
      try await withCheckedThrowingContinuation {
        (continuation: CheckedContinuation<Void, Error>) in
        center.add(request) { @Sendable error in
          if let error { continuation.resume(throwing: error) } else { continuation.resume() }
        }
      }
      return true
    } catch {
      issue = error.localizedDescription
      return false
    }
  }
  private func saveBudget() {
    if let data = try? JSONEncoder().encode(budget) {
      UserDefaults.standard.set(data, forKey: "notifications.budget")
    }
  }

  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter,
    didReceive response: UNNotificationResponse
  ) async {
    let trust = response.actionIdentifier == "reviewTrust"
    let raw = response.notification.request.content.userInfo["alertId"] as? String
    let id = raw.flatMap(UInt64.init)
    await MainActor.run {
      openMain?()
      onOpen?(id, trust)
    }
  }
  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter,
    willPresent notification: UNNotification
  ) async -> UNNotificationPresentationOptions { [.banner, .sound] }
}
