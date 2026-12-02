import AppKit
import Foundation
import OSLog
import Observation
import UniformTypeIdentifiers

struct ActivityPoint: Identifiable {
  let id: UInt64
  let up: Float
  let down: Float
  let alert: Bool
}

@MainActor final class WorkspaceStartup {
  private var pending = true
  private var fallback: Task<Void, Never>?

  func waitForDrawable(timeout: Duration, begin: @escaping @MainActor () -> Void) {
    guard pending, fallback == nil else { return }
    let deadline = ContinuousClock.now.advanced(by: timeout)
    fallback = Task {
      do { try await Task.sleep(until: deadline, clock: .continuous) } catch { return }
      begin()
    }
  }

  func begin(_ start: () -> Void) {
    guard pending else { return }
    cancel()
    start()
  }

  func cancel() {
    pending = false
    fallback?.cancel()
    fallback = nil
  }
}

@MainActor @Observable
final class Workspace {
  private let log = Logger(subsystem: "io.github.flamingoff.netglobe", category: "engine")
  let client = EngineClient()
  let helper = HelperController()
  let subscriptions = TrackerSubscriptionUpdater()
  let geo = GeoMaintenance()
  let notifications = NotificationManager()
  let presence = ApplicationMonitor()
  var confirmNotificationTrust: AlertRow?
  var awaitingApproval = false
  var source = TrafficSource.demo("demo")
  var tab = WorkspaceTab.globe {
    didSet {
      if !started && tab != .globe && tab != .stars { begin() }
    }
  }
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
  var restartAvailable = false
  var animationPaused = false
  var inspectorVisible = true
  var cameraReset = 0
  var window = "live"
  var cities: [City] = []
  var started = false
  @ObservationIgnored private let startup = WorkspaceStartup()
  @ObservationIgnored private var poller: Task<Void, Never>?
  @ObservationIgnored let presentation = PresentationProbe()
  @ObservationIgnored private var maintenance: Task<Void, Never>?
  private var generation = 0

  var status: String {
    if case .terminal = source {
      if frame.sequence == 0 || frame.sourceState == 0 {
        return String(localized: "Waiting for Terminal")
      }
    }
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

  func waitForFirstDrawable() {
    // Menu-bar-only and hidden windows may never have a drawable. The watchdog belongs
    // to the application and leaves a visible globe its full 1.5-second launch budget.
    startup.waitForDrawable(timeout: .seconds(2)) { [weak self] in self?.begin() }
  }

  func begin() { startup.begin(startWorkspace) }

  private func startWorkspace() {
    LaunchStage.point("workspace_begin")
    started = true
    notifications.registerCategories()
    Task {
      cities = await Task.detached(priority: .utility) { CityCatalog.load() }.value
    }
    helper.refresh()
    var initial: TrafficSource =
      UserDefaults.standard.bool(forKey: "capture.preferLocal") && helper.canAuthenticate
        && helper.status == .enabled
      ? .helper : .demo("demo")
    #if DEBUG
      let defaults = UserDefaults.standard
      if let replay = defaults.string(forKey: "NGReplay") {
        initial = .replay(URL(fileURLWithPath: replay))
      } else if defaults.string(forKey: "NGSource") == "devHelper" {
        initial = .devHelper
      } else if let value = defaults.string(forKey: "NGSource"), value.hasPrefix("synthetic:") {
        initial = .demo(String(value.dropFirst("synthetic:".count)))
      }
    #endif
    notifications.onOpen = { [weak self] id, trust in
      guard let self else { return }
      self.tab = .alerts
      if self.source.localCapture, let alert = self.alerts.first(where: { $0.id == id }) {
        self.select(.alert(alert.id))
        if trust { self.confirmNotificationTrust = alert }
      }
    }
    maintenance = Task { [weak self] in
      while !Task.isCancelled {
        guard let self else { return }
        self.helper.refresh()
        if self.awaitingApproval && self.helper.status == .enabled {
          self.activate(.helper)
        }
        do { try await Task.sleep(for: .seconds(1)) } catch { return }
      }
    }
    // Onboarding can choose a source (for example Terminal capture) before the first drawable
    // or the launch fallback starts the workspace. Keep that choice instead of replacing it.
    if generation == 0 { activate(initial) }
  }

  func startTerminalCapture() {
    do { activate(.terminal(try TerminalCapture())) } catch { issue = error.localizedDescription }
  }

  func requestCapture() {
    guard helper.canAuthenticate else {
      startTerminalCapture()
      return
    }
    helper.refresh()
    if helper.status == .enabled {
      activate(.helper)
      return
    }
    if helper.status == .notRegistered || helper.status == .notFound {
      helper.register()
    }
    awaitingApproval = helper.issue == nil && helper.status == .requiresApproval
    if helper.status == .enabled { activate(.helper) }
  }

  func removeHelper(repair: Bool = false) async {
    awaitingApproval = false
    helper.issue = nil
    do {
      let live = source == .helper
      let cleanup = live ? client : EngineClient()
      do {
        try await helper.removeService(client: cleanup, openSession: !live)
      } catch {
        if !live { await cleanup.close() }
        throw error
      }
      if !live { await cleanup.close() }
      if live { activate(.demo("demo")) }
      if repair { requestCapture() }
    } catch { helper.issue = error.localizedDescription }
  }

  func activate(_ next: TrafficSource, retry: Int = 0) {
    presentation.reset(live: next.localCapture)
    awaitingApproval = false
    if case .terminal(let old) = source, source != next { old.remove() }
    UserDefaults.standard.set(next == .helper, forKey: "capture.preferLocal")
    generation += 1
    let token = generation
    let previous = poller
    previous?.cancel()
    source = next
    confirmNotificationTrust = nil
    presence.stop()
    notifications.reset()
    subscriptions.reset(localCapture: next.localCapture)
    connecting = true
    restartAvailable = false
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
        log.info("engine.open")
        try await client.open(next)
        guard generation == token else { return }
        connecting = false
        log.info("engine.ready")
        let home = UserDefaults.standard.string(forKey: "ui.homeCity") ?? ""
        sendHome(home)
        if next.localCapture {
          presence.start(self)
          send("settings.set", ["patch": ["notificationsEnabled": notifications.enabled]])
        }
        var tick = 0
        var consecutive = retry
        var lastAlertCount = 0
        while !Task.isCancelled {
          if await client.failed() {
            guard generation == token else { return }
            log.error("engine.failed")
            presence.stop()
            await client.close()
            guard generation == token else { return }
            if consecutive >= 5 {
              connecting = false
              restartAvailable = true
              frame = TrafficFrame()
              issue = String(localized: "Traffic analysis stopped after repeated failures.")
              return
            }
            let delay = 1 << consecutive
            connecting = true
            issue = String(localized: "Traffic analysis stopped. Restarting in \(delay) seconds.")
            try await Task.sleep(for: .seconds(delay))
            if !Task.isCancelled && generation == token { activate(next, retry: consecutive + 1) }
            return
          }
          let snapshot = await client.frame(after: frame.sequence)
          guard generation == token else { return }
          if let snapshot {
            if case .terminal(let session) = next, snapshot.sourceState != 0,
              frame.sequence == 0 || frame.sourceState != snapshot.sourceState
            {
              session.remove()
            }
            frame = snapshot
            let hidden = Set(snapshot.apps.filter(\.hidden).map(\.id))
            if hiddenApps != hidden { hiddenApps = hidden }
          }
          if tick % 10 == 0 {
            if tick != 0 && tick % 300 == 0 { presence.idle() }
            if tick % 600 == 0 {
              Task { await subscriptions.refreshIfDue(client: client) }
              if next.localCapture { Task { await geo.refreshIfDue(client: client) } }
            }
            if let failure = await client.lastFailure(), token == generation { issue = failure }
            await refreshTables(
              token: token, includeFlows: filter.historyDays == nil || tick % 100 == 0)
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
          if tick >= 600 { consecutive = 0 }
          try await Task.sleep(for: .milliseconds(100))
        }
      } catch is CancellationError {
      } catch {
        guard generation == token else { return }
        log.error("engine.failed")
        connecting = false
        issue = error.localizedDescription
      }
    }
  }

  private func refreshTables(token: Int, includeFlows: Bool) async {
    do {
      let current = filter
      let flows = includeFlows ? try await client.flows(current) : nil
      let alertRows = try await client.alerts()
      let ranking = try await client.countries()
      guard token == generation else { return }
      if let flows, filter == current { flowPage = flows }
      alerts = alertRows
      countries = ranking
      if source.localCapture { await notifications.receive(alertRows) }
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
        guard generation == token else { return }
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

  func sendHome(_ city: String) {
    let value: Any = city.isEmpty ? NSNull() as Any : city as Any
    send("settings.set", ["patch": ["homeCityId": value]])
    cameraReset += 1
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
    startup.cancel()
    log.info("engine.stop")
    presence.stop()
    if case .terminal(let capture) = source { capture.remove() }
    generation += 1
    poller?.cancel()
    maintenance?.cancel()
    await poller?.value
    await client.close()
  }
}
