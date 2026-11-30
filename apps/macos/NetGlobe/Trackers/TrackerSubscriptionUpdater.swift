import Foundation
import Observation

struct Subscription: Identifiable, Codable, Sendable {
  let id: String
  let url: URL
  let listId: UInt64
  var checked: Date
  var etag: String?
  var modified: String?
}

@MainActor @Observable
final class TrackerSubscriptionUpdater {
  private let defaultsKey = "trackerSubscriptions.v1"
  private var persist = false
  private var epoch = 0
  private var activeEpoch: Int?
  var items: [Subscription] = []
  var issue: String?
  var busy: Bool { activeEpoch == epoch }

  func reset(localCapture: Bool) {
    epoch += 1
    persist = localCapture
    issue = nil
    if persist, let data = UserDefaults.standard.data(forKey: defaultsKey),
      let saved = try? JSONDecoder().decode([Subscription].self, from: data)
    {
      items = saved
    } else {
      items = []
    }
  }
  private func save() {
    if persist, let data = try? JSONEncoder().encode(items) {
      UserDefaults.standard.set(data, forKey: defaultsKey)
    }
  }
  func cleared() {
    epoch += 1
    items = []
    issue = nil
    save()
  }
  func update(_ raw: String, client: EngineClient) async {
    guard !busy else { return }
    guard let url = URL(string: raw), url.scheme?.lowercased() == "https",
      let host = url.host?.lowercased(), url.user == nil, url.password == nil
    else {
      issue = String(localized: "Enter an HTTPS list URL without embedded credentials.")
      return
    }
    let token = epoch
    activeEpoch = token
    issue = nil
    defer { if activeEpoch == token { activeEpoch = nil } }
    let existing = items.first { $0.url == url }
    do {
      var request = URLRequest(url: url)
      request.setValue(existing?.etag, forHTTPHeaderField: "If-None-Match")
      request.setValue(existing?.modified, forHTTPHeaderField: "If-Modified-Since")
      let file = try await LocalDownload(hosts: [host], port: url.port, limit: 50 * 1024 * 1024)
        .fetch(request)
      defer { try? FileManager.default.removeItem(at: file.url) }
      guard token == epoch else { return }
      if file.status == 304, let i = items.firstIndex(where: { $0.id == existing?.id }) {
        items[i].checked = Date()
        save()
        return
      }
      guard file.status == 200 else { throw URLError(.badServerResponse) }
      let listId: UInt64
      if let old = existing {
        let args = try JSONSerialization.data(withJSONObject: [
          "path": file.url.path, "listId": old.listId,
        ])
        _ = try await client.commandResult("trackers.apply_update", data: args)
        listId = old.listId
      } else {
        let args = try JSONEncoder().encode(["path": file.url.path, "name": host])
        let answer = try await client.commandResult("trackers.import", data: args)
        struct ListID: Decodable { let listId: UInt64 }
        listId = try JSONDecoder().decode(ListID.self, from: answer).listId
      }
      guard token == epoch else { return }
      items.removeAll { $0.url == url }
      items.append(
        Subscription(
          id: existing?.id ?? UUID().uuidString, url: url, listId: listId,
          checked: Date(), etag: file.etag, modified: file.modified))
      save()
    } catch {
      if token == epoch {
        issue = error.localizedDescription
        if let i = items.firstIndex(where: { $0.url == url }) {
          items[i].checked = Date()
          save()
        }
      }
    }
  }
  func refreshIfDue(client: EngineClient) async {
    guard persist, !busy,
      let item = items.first(where: { Date().timeIntervalSince($0.checked) >= 86400 })
    else { return }
    await update(item.url.absoluteString, client: client)
  }
  func remove(_ item: Subscription, client: EngineClient) async {
    let token = epoch
    do {
      let args = try JSONEncoder().encode(["listId": item.listId])
      _ = try await client.commandResult("trackers.remove", data: args)
      guard token == epoch else { return }
      items.removeAll { $0.id == item.id }
      save()
    } catch { if token == epoch { issue = error.localizedDescription } }
  }
}
