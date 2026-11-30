import AppKit
import NetGlobeCore
import SwiftUI
import UniformTypeIdentifiers

struct City: Decodable, Identifiable, Sendable {
  let id, name, country: String
  let lat, lon: Float
}

enum CityCatalog {
  static let all: [City] = {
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
  @AppStorage("ui.autoRotate") private var autoRotate = true
  @AppStorage("ui.colorblind") private var alternate = false
  @AppStorage("ui.homeCity") private var city = ""
  @State private var days = 7
  @State private var selection = "capture"
  @AppStorage("maxmind.account") private var account = ""
  @State private var password = ""
  @State private var selectedEdition = "GeoLite2-City"
  @State private var geoBusy = false
  @State private var geoMessage = ""
  @State private var listURL = ""

  var body: some View {
    TabView(selection: $selection) {
      Form {
        Section("Capture component") {
          LabeledContent("Status", value: model.helper.label)
          if !model.helper.packaged {
            Text("This build does not contain the capture component.").foregroundStyle(.secondary)
          }
          if let problem = model.helper.issue { Text(verbatim: problem).foregroundStyle(.orange) }
          HStack {
            Button("Install") { model.helper.register() }.disabled(
              !model.helper.packaged || model.helper.status == .enabled)
            if model.helper.status == .requiresApproval {
              Button("Open System Settings") { model.helper.settings() }
            }
            Button("Uninstall") { Task { await model.helper.unregister() } }
              .disabled(
                model.helper.busy || model.helper.status == .notRegistered
                  || model.helper.status == .notFound)
            if model.helper.status == .enabled {
              Button("Repair component") {
                Task {
                  if model.source == .helper { model.activate(.demo("demo")) }
                  await model.helper.unregister()
                  if model.helper.issue == nil { model.helper.register() }
                }
              }.disabled(model.helper.busy)
            }
          }
          Button("Start local capture") { model.activate(.helper) }
            .disabled(model.helper.status != .enabled)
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
          Picker("Home location", selection: $city) {
            Text("Use source or time zone").tag("")
            ForEach(CityCatalog.all) { city in
              Text(verbatim: city.name + " · " + city.country).tag(city.id)
            }
          }.onChange(of: city) { _, _ in model.cameraReset += 1 }
        }
        Section("Geographic data") {
          Text("Import a local MaxMind City or ASN database to locate captured destinations.")
          Button("Import .mmdb…") {
            chooseFile(
              type: UTType(filenameExtension: "mmdb") ?? .data, operation: "geo.import_mmdb")
          }
        }
        Section("Download from MaxMind") {
          TextField("Account ID", text: $account)
          SecureField("License key", text: $password)
          Picker("Database", selection: $selectedEdition) {
            Text(verbatim: "GeoLite2-City").tag("GeoLite2-City")
            Text(verbatim: "GeoLite2-ASN").tag("GeoLite2-ASN")
          }
          Button("Download and install") {
            let savedAccount = account.trimmingCharacters(in: .whitespacesAndNewlines)
            let secret = password.isEmpty ? (GeoDownloader.key(savedAccount) ?? "") : password
            let edition = selectedEdition
            geoBusy = true
            geoMessage = ""
            Task {
              defer { geoBusy = false }
              do {
                try await GeoDownloader.install(
                  edition: edition, account: savedAccount, password: secret, client: model.client)
                try GeoDownloader.save(secret, for: savedAccount)
                password = ""
                geoMessage = String(localized: "Database installed.")
              } catch { geoMessage = error.localizedDescription }
            }
          }.disabled(geoBusy || account.isEmpty)
          if geoBusy { ProgressView() }
          if !geoMessage.isEmpty { Text(verbatim: geoMessage).textSelection(.enabled) }
        }
      }.formStyle(.grouped).tabItem { Label("Geography", systemImage: "globe") }.tag("geo")
      Form {
        Section("History") {
          Stepper("Keep connection summaries for \(days) days", value: $days, in: 0...90)
          Text("Set to zero to turn off connection history.").font(.caption).foregroundStyle(
            .secondary)
          Button("Apply retention period") {
            model.send("settings.set", ["patch": ["retentionDays": days]])
          }
        }
        Section("Detection") {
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
      }.formStyle(.grouped).tabItem { Label("Data", systemImage: "externaldrive") }.tag("data")
      Form {
        Section("NetGlobe") {
          Text(
            verbatim: "NetGlobe " + String(cString: ng_build_version()) + " · ABI "
              + String(ng_abi_version())
          )
          .accessibilityIdentifier("coreVersion")
          Text(
            "Maps use public-domain Natural Earth data. Time zone positions come from the IANA time zone database."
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
    .task {
      if let value = try? await model.client.retention() { days = value }
      while !Task.isCancelled {
        model.helper.refresh()
        do { try await Task.sleep(for: .seconds(1)) } catch { return }
      }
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
