import AppKit
import Darwin
import NetGlobeCore
import SwiftUI
import UniformTypeIdentifiers

struct City: Decodable, Identifiable, Sendable {
  let id, name, country: String
  let lat, lon: Float
}
enum CityCatalog {
  static let all: [City] = {
    let stage = LaunchStage.begin("swift_cities_json")
    defer { LaunchStage.end(stage) }
    guard let url = Bundle.main.url(forResource: "cities", withExtension: "json"),
      let data = try? Data(contentsOf: url)
    else { return [] }
    return (try? JSONDecoder().decode([City].self, from: data)) ?? []
  }()
  static func coordinate(for id: String) -> Coordinate? {
    all.first { $0.id == id }.map { Coordinate(latitude: $0.lat, longitude: $0.lon) }
  }
}
struct Preferences: View {
  @Bindable var model: Workspace
  @Environment(\.openWindow) private var openWindow
  @AppStorage("ui.autoRotate") private var autoRotate = true
  @AppStorage("ui.colorblind") private var alternate = false
  @AppStorage("ui.quality") private var quality = "auto"
  @AppStorage("ui.bloom") private var bloom = true
  @AppStorage("ui.labels") private var labels = true
  @State private var values = EngineClient.Settings()
  @State private var saved: EngineClient.Settings?
  @State private var applying = false
  @State private var settingsMessage: String?
  @State private var confirmClear = false
  @AppStorage("ui.menuBar") private var menuBar = true
  @State private var selection = "capture"
  @State private var listURL = ""
  @State private var networkInterfaces: [String] = []

  private var terminalActive: Bool {
    if case .terminal = model.source { return true }
    return false
  }

  var body: some View {
    TabView(selection: $selection) {
      Form {
        Section("Terminal capture") {
          if case .terminal(let session) = model.source {
            TerminalCaptureControls(model: model, session: session)
          } else {
            Text(
              "Terminal capture uses the same per-packet limit as the capture component. Application names depend on sockets visible to your account."
            )
            Button("Capture with Terminal…") { model.startTerminalCapture() }
          }
        }
        Section("Capture component") {
          LabeledContent("Status", value: model.helper.label)
          if !model.helper.packaged {
            Text("This build does not contain the capture component.").foregroundStyle(.secondary)
          }
          if let problem = model.helper.issue { Text(verbatim: problem).foregroundStyle(.orange) }
          HStack {
            Button("Install") { model.requestCapture() }.disabled(
              !model.helper.canAuthenticate || !model.helper.packaged
                || model.helper.status == .enabled)
            if model.helper.status == .requiresApproval {
              Button("Open System Settings") {
                model.requestCapture()
                model.helper.settings()
              }
            }
            Button("Uninstall") { Task { await model.removeHelper() } }
              .disabled(
                model.helper.busy || model.helper.status == .notRegistered
                  || model.helper.status == .notFound)
            if model.helper.status == .enabled {
              Button("Repair component") {
                Task { await model.removeHelper(repair: true) }
              }.disabled(model.helper.busy)
            }
          }
          Button("Start local capture") { model.activate(.helper) }
            .disabled(!model.helper.canAuthenticate || model.helper.status != .enabled)
        }
        Section("Other sources") {
          Button("Synthetic demo") { model.activate(.demo("demo")) }
          Button("Open capture…") { model.chooseReplay() }
          Text("Demo and replay sessions use temporary storage.").font(.caption).foregroundStyle(
            .secondary)
        }
      }.formStyle(.grouped).tabItem { Label("Capture", systemImage: "waveform.path.ecg") }.tag(
        "capture")
      Form {
        Section("Globe") {
          Toggle("Rotate after 30 seconds of inactivity", isOn: $autoRotate)
          Toggle("Color-blind palette", isOn: $alternate)
          Toggle("Glow around bright traffic", isOn: $bloom)
          Toggle("Show place and application labels", isOn: $labels)
          Picker("Rendering quality", selection: $quality) {
            Text("Automatic").tag("auto")
            Text("High").tag("high")
            Text("Medium").tag("medium")
            Text("Low").tag("low")
          }
          HomeLocationPicker(model: model)
          Toggle("Show NetGlobe in the menu bar", isOn: $menuBar)
        }
        GeoSetup(model: model)
      }.formStyle(.grouped).tabItem { Label("Geography", systemImage: "globe") }.tag("geo")
      Form {
        Section("History") {
          Stepper(
            "Keep connection summaries for \(values.retentionDays) days",
            value: $values.retentionDays, in: 0...90)
          Text("Set to zero to turn off connection history.").font(.caption).foregroundStyle(
            .secondary)
          Toggle("Record hostnames in connection history", isOn: $values.recordHostnames)
          Toggle("Show local network connections", isOn: $values.showLan)
          Toggle("Include loopback control traffic", isOn: $values.loopbackCapture)
            .disabled(terminalActive)
          Toggle("Merge correlated proxy traffic", isOn: $values.mergeProxyTraffic)
          Picker("Interfaces", selection: $values.interfaces) {
            Text("All interfaces").tag(EngineClient.Interfaces.all)
            ForEach(networkInterfaces, id: \.self) { name in
              Text(verbatim: name).tag(EngineClient.Interfaces.only([name]))
            }
            if case .only(let names) = values.interfaces,
              names.count != 1 || !networkInterfaces.contains(names[0])
            {
              Text(verbatim: names.joined(separator: ", ")).tag(values.interfaces)
            }
          }
          .disabled(terminalActive)
          if terminalActive {
            Text(
              "Terminal capture uses the macOS default interfaces, which exclude loopback and tunnels."
            )
            .font(.caption).foregroundStyle(.secondary)
          }
          Picker("Detection sensitivity", selection: $values.sensitivity) {
            Text("Low").tag("low")
            Text("Standard").tag("standard")
            Text("High").tag("high")
          }
          Button("Apply changes") {
            let request = values
            let source = model.source
            applying = true
            Task {
              defer { applying = false }
              do {
                let result = try await model.client.saveSettings(request)
                if source == model.source {
                  saved = result
                  values = result
                  settingsMessage = String(localized: "Changes saved.")
                }
              } catch {
                if source == model.source {
                  if let current = try? await model.client.settings() {
                    saved = current
                    values = current
                  }
                  settingsMessage = error.localizedDescription
                }
              }
            }
          }.disabled(saved == nil || applying || saved == values)
          if let settingsMessage { Text(verbatim: settingsMessage).textSelection(.enabled) }
          Button("Clear recorded data…", role: .destructive) { confirmClear = true }
          Text("Demo and replay sessions use temporary storage.").font(.caption).foregroundStyle(
            .secondary)
        }
        Section("Detection") {
          Toggle(
            "Notify me about high-risk security alerts",
            isOn: Binding(
              get: { model.notifications.enabled },
              set: { value in
                Task { await model.notifications.setEnabled(value, client: model.client) }
              }
            )
          ).disabled(model.notifications.busy)
          if let issue = model.notifications.issue {
            Text(verbatim: issue).foregroundStyle(.orange)
          }
          Button("Import tracker list…") {
            chooseFile(type: .plainText, operation: "trackers.import")
          }
          Text("Accepts domains, hosts files and Adblock domain rules.").foregroundStyle(.secondary)
          TextField("HTTPS subscription URL", text: $listURL)
          Button("Subscribe and download") {
            Task { await model.subscriptions.update(listURL, client: model.client) }
          }.disabled(listURL.isEmpty || model.subscriptions.busy)
          if let error = model.subscriptions.issue {
            Text(verbatim: error).foregroundStyle(.orange)
          }
          ForEach(model.subscriptions.items) { item in
            HStack {
              Text(verbatim: item.url.host ?? item.url.lastPathComponent)
              Spacer()
              Button("Update") {
                Task {
                  await model.subscriptions.update(item.url.absoluteString, client: model.client)
                }
              }
              Button("Remove") {
                Task { await model.subscriptions.remove(item, client: model.client) }
              }
            }.disabled(model.subscriptions.busy)
          }
        }
        DetectionSettings(model: model)
      }.formStyle(.grouped).tabItem { Label("Data", systemImage: "externaldrive") }.tag("data")
      Form {
        Section("NetGlobe") {
          Button("Diagnostics") { openWindow(id: "diagnostics") }
          Text(
            verbatim: "NetGlobe " + String(cString: ng_build_version()) + " · ABI "
              + String(ng_abi_version())
          )
          .accessibilityIdentifier("coreVersion")
          Text(
            "Maps use public-domain Natural Earth data. Time zone positions come from the IANA time zone database."
          )
          ForEach(["NOTICE", "third-party-licenses.html"], id: \.self) { name in
            if let url = Bundle.main.resourceURL?.appendingPathComponent(name),
              FileManager.default.fileExists(atPath: url.path)
            {
              Button(name) { NSWorkspace.shared.open(url) }
            }
          }
          Text(
            "This product includes GeoLite2 data created by MaxMind, available from https://www.maxmind.com."
          )
          Text("IP to Country Lite data by DB-IP, licensed under CC BY 4.0.")
          Link(
            "DB-IP attribution",
            destination: URL(string: "https://db-ip.com/db/download/ip-to-country-lite")!)
          Link(
            "Creative Commons Attribution 4.0",
            destination: URL(string: "https://creativecommons.org/licenses/by/4.0/")!)
        }
      }.formStyle(.grouped).tabItem { Label("About", systemImage: "info.circle") }.tag("about")
    }
    .padding(10).frame(width: 540, height: 445)
    .task(id: model.source) {
      var addresses: UnsafeMutablePointer<ifaddrs>?
      if getifaddrs(&addresses) == 0, let first = addresses {
        defer { freeifaddrs(first) }
        var names: Set<String> = []
        var current = addresses
        while let address = current {
          if let name = address.pointee.ifa_name { names.insert(String(cString: name)) }
          current = address.pointee.ifa_next
        }
        networkInterfaces = names.sorted()
      }
      settingsMessage = nil
      saved = nil
      while !Task.isCancelled {
        if !model.connecting, let current = try? await model.client.settings() {
          if !Task.isCancelled {
            saved = current
            values = current
          }
          return
        }
        do { try await Task.sleep(for: .milliseconds(250)) } catch { return }
      }
    }
    .confirmationDialog("Clear recorded data for this source?", isPresented: $confirmClear) {
      Button("Clear recorded data", role: .destructive) {
        Task {
          do {
            _ = try await model.client.commandResult("data.clear_all", data: Data("{}".utf8))
            let current = try await model.client.settings()
            saved = current
            values = current
            model.select(nil)
            model.history = []
            model.notifications.reset()
            model.subscriptions.cleared()
            settingsMessage = String(localized: "Recorded data cleared.")
          } catch { settingsMessage = error.localizedDescription }
        }
      }
    } message: {
      Text(
        "This clears connection history, alerts, learned patterns, trust rules and tracker lists for the active source."
      )
    }
  }
  private func chooseFile(type: UTType, operation: String) {
    let panel = NSOpenPanel()
    panel.allowedContentTypes = [type]
    panel.canChooseDirectories = false
    guard panel.runModal() == .OK, let url = panel.url else { return }
    model.send(operation, ["path": url.path, "name": url.lastPathComponent])
  }
}
