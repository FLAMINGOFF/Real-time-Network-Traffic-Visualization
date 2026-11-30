import AppKit
import Foundation
import Observation
import UniformTypeIdentifiers

struct ActivityPoint: Identifiable {
  let id: UInt64
  let up: Float
  let down: Float
  let alert: Bool
}

@MainActor @Observable
final class Workspace {
  let client = EngineClient()
  let helper = HelperController()
  let subscriptions = TrackerSubscriptionUpdater()
  var source = TrafficSource.demo("demo")
  var tab = WorkspaceTab.globe
  var frame = TrafficFrame()
  var selection: Selection?
  var hiddenApps: Set<UInt32> = []
  var filter = FlowFilter()
  var flowPage = FlowPage(total: 0, rows: [])
  var pinnedFlow: FlowRow?
  var alerts: [AlertRow] = []
  var countries: [CountryRow] = []
  var history: [ActivityPoint] = []
  var issue: String?
  var connecting = false
  var animationPaused = false
  var inspectorVisible = true
  var cameraReset = 0
  var window = "live"
  var started = false
  @ObservationIgnored private var poller: Task<Void, Never>?
  private var generation = 0

  var status: String {
    if connecting { return String(localized: "Connecting") }
    if frame.sequence == 0 { return String(localized: "No data") }
    switch frame.sourceState {
    case 0: return String(localized: "Connecting")
    case 1: return String(localized: "Running")
    case 2: return String(localized: "Stalled")
    case 3: return String(localized: "Disconnected")
    case 4: return String(localized: "Version mismatch")
    case 5: return String(localized: "Permission required")
    case 6: return String(localized: "Replay finished")
    case 7: return String(localized: "Stopped")
    default: return String(localized: "Unknown")
    }
  }

  func begin() {
    guard !started else { return }
    started = true
    var initial = TrafficSource.demo("demo")
    #if DEBUG
      let defaults = UserDefaults.standard
      if let replay = defaults.string(forKey: "NGReplay") {
        initial = .replay(URL(fileURLWithPath: replay))
      } else if let value = defaults.string(forKey: "NGSource"), value.hasPrefix("synthetic:") {
        initial = .demo(String(value.dropFirst("synthetic:".count)))
      }
    #endif
    activate(initial)
  }

  func activate(_ next: TrafficSource) {
    generation += 1
    let token = generation
    let previous = poller
    previous?.cancel()
    source = next
    subscriptions.reset(localCapture: next == .helper)
    connecting = true
    issue = nil
    frame = TrafficFrame()
    flowPage = FlowPage(total: 0, rows: [])
    alerts = []
    countries = []
    history = []
    pinnedFlow = nil
    hiddenApps = []
    filter = FlowFilter()
    window = "live"
    selection = nil
    cameraReset += 1
    poller = Task {
      await previous?.value
      guard !Task.isCancelled else { return }
      do {
        try await client.open(next)
        guard generation == token else { return }
        connecting = false
        var tick = 0
        var lastAlertCount = 0
        while !Task.isCancelled {
          let snapshot = await client.frame(after: frame.sequence)
          guard generation == token else { return }
          if let snapshot { frame = snapshot }
          if tick % 10 == 0 {
            helper.refresh()
            if tick % 600 == 0 { Task { await subscriptions.refreshIfDue(client: client) } }
            if let failure = await client.lastFailure(), token == generation { issue = failure }
            await refreshTables(token: token)
            if generation == token, frame.sequence > 0 {
              let second = frame.timeUs / 1_000_000
              if history.last?.id != second {
                history.append(
                  ActivityPoint(
                    id: second, up: frame.up, down: frame.down,
                    alert: frame.alerts > lastAlertCount))
                lastAlertCount = frame.alerts
                if history.count > 300 { history.removeFirst(history.count - 300) }
              }
            }
          }
          tick += 1
          try await Task.sleep(for: .milliseconds(100))
        }
      } catch is CancellationError {
      } catch {
        guard generation == token else { return }
        connecting = false
        issue = error.localizedDescription
      }
    }
  }

  private func refreshTables(token: Int) async {
    do {
      let current = filter
      let flows = try await client.flows(current)
      let alertRows = try await client.alerts()
      let ranking = try await client.countries()
      guard token == generation else { return }
      if filter == current { flowPage = flows }
      alerts = alertRows
      countries = ranking
    } catch {
      if token == generation { issue = error.localizedDescription }
    }
  }

  func refreshFilter() async {
    let token = generation
    let requested = filter
    do {
      let page = try await client.flows(requested)
      if token == generation && requested == filter { flowPage = page }
    } catch {
      if token == generation && !connecting { issue = error.localizedDescription }
    }
  }

  func send(_ name: String, _ args: [String: Any]) {
    let token = generation
    do {
      let data = try JSONSerialization.data(withJSONObject: args)
      Task {
        do { try await client.command(name, data: data) } catch {
          if token == generation { issue = error.localizedDescription }
        }
      }
    } catch { issue = error.localizedDescription }
  }

  func chooseReplay() {
    let panel = NSOpenPanel()
    panel.allowedContentTypes = [
      UTType(filenameExtension: "pcap") ?? .data,
      UTType(filenameExtension: "cap") ?? .data,
    ]
    panel.canChooseDirectories = false
    if panel.runModal() == .OK, let url = panel.url { activate(.replay(url)) }
  }

  func select(_ value: Selection?) {
    if case .flow(let id) = value {
      pinnedFlow =
        flowPage.rows.first { $0.id == id } ?? pinnedFlow.flatMap { $0.id == id ? $0 : nil }
    }
    selection = value
    inspectorVisible = value != nil
  }

  func export(format: String) {
    let panel = NSSavePanel()
    panel.allowedContentTypes = [format == "csv" ? .commaSeparatedText : .json]
    panel.nameFieldStringValue = "NetGlobe." + format
    guard panel.runModal() == .OK, let url = panel.url else { return }
    let request = filter
    Task {
      do { _ = try await client.export(to: url.path, format: format, filter: request) } catch {
        issue = error.localizedDescription
      }
    }
  }

  func shutdown() async {
    generation += 1
    poller?.cancel()
    await poller?.value
    await client.close()
  }
}
