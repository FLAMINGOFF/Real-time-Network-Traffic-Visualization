import AppKit
import SwiftUI
import UniformTypeIdentifiers

struct GeoSetup: View {
  @Bindable var model: Workspace
  @State private var account = UserDefaults.standard.string(forKey: "maxmind.account") ?? ""
  @AppStorage("geo.autoUpdate") private var autoUpdate = false
  @State private var password = ""
  @State private var edition = "GeoLite2-City"
  @State private var slots: [String: EngineClient.GeoSlot] = [:]
  var body: some View {
    Section("Geographic data") {
      ForEach(["city", "asn", "fallback"], id: \.self) { key in
        if let slot = slots[key], slot.active || slot.expired {
          HStack {
            Text(verbatim: slot.type ?? (key == "fallback" ? "DB-IP" : "GeoLite2"))
            Spacer()
            if slot.expired {
              Text("Expired").foregroundStyle(.orange)
            } else if let epoch = slot.buildEpoch {
              Text(Date(timeIntervalSince1970: Double(epoch)), style: .date)
            }
          }
        }
      }
      Button("Import .mmdb…") {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [UTType(filenameExtension: "mmdb") ?? .data]
        panel.canChooseDirectories = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        Task {
          do {
            let args = try JSONEncoder().encode(["path": url.path])
            _ = try await model.client.commandResult("geo.import_mmdb", data: args)
            model.geo.message = String(localized: "Database installed.")
          } catch { model.geo.message = error.localizedDescription }
        }
      }
    }.task {
      while !Task.isCancelled {
        if !model.connecting, let result = try? await model.client.geoSlots() { slots = result }
        do { try await Task.sleep(for: .seconds(3)) } catch { return }
      }
    }
    Section("Download from MaxMind") {
      TextField("Account ID", text: $account)
      SecureField("License key", text: $password)
      Picker("Database", selection: $edition) {
        Text(verbatim: "GeoLite2-City").tag("GeoLite2-City")
        Text(verbatim: "GeoLite2-ASN").tag("GeoLite2-ASN")
      }
      Button("Download and install") {
        Task {
          await model.geo.install(
            edition: edition, account: account, password: password, client: model.client)
          password = ""
        }
      }.disabled(model.geo.busy || account.isEmpty)
      Toggle("Check downloaded databases daily during local capture", isOn: $autoUpdate)
      if model.geo.busy { ProgressView().accessibilityLabel("Updating geographic data") }
    }
    if !model.geo.message.isEmpty {
      Text(verbatim: model.geo.message).textSelection(.enabled)
    }
  }
}
struct HomeLocationPicker: View {
  let model: Workspace
  @AppStorage("ui.homeCity") private var city = ""
  var body: some View {
    Picker("Home location", selection: $city) {
      Text("Use source or time zone").tag("")
      ForEach(CityCatalog.all) { city in
        Text(verbatim: city.name + " · " + city.country).tag(city.id)
      }
    }.onChange(of: city) { _, city in model.sendHome(city) }
  }
}
struct Onboarding: View {
  @Bindable var model: Workspace
  let finish: () -> Void
  @State private var step = 0
  var body: some View {
    VStack(alignment: .leading, spacing: 15) {
      Group {
        switch step {
        case 0: Text("Welcome to NetGlobe")
        case 1: Text("Choose a traffic source")
        case 2: Text("Geographic data")
        default: Text("Home location")
        }
      }.font(.title.bold()).accessibilityAddTraits(.isHeader)
      switch step {
      case 0:
        Text("See where your apps connect. Packet analysis and IP lookup stay on this Mac.")
        Text("Use local capture on a Mac you own or have permission to administer.")
        Text("The synthetic demo runs without administrator approval.").foregroundStyle(.secondary)
      case 1:
        Text("macOS requires administrator approval to capture traffic from other apps.")
        LabeledContent("Capture component", value: model.helper.label)
        if let issue = model.helper.issue { Text(verbatim: issue).foregroundStyle(.orange) }
        if model.helper.status == .requiresApproval {
          Text("Allow NetGlobe in System Settings → General → Login Items & Extensions.")
          Button("Open System Settings") {
            model.requestCapture()
            model.helper.settings()
          }
        }
        if model.source == .helper {
          LabeledContent("Local capture", value: model.status)
          if let issue = model.issue { Text(verbatim: issue).textSelection(.enabled) }
        } else {
          Button("Set up local capture") { model.requestCapture() }
            .disabled(
              !model.helper.canAuthenticate || !model.helper.packaged
                || model.helper.status == .requiresApproval)
        }
        Button("Capture with Terminal…") {
          model.startTerminalCapture()
          if case .terminal = model.source { finish() }
        }
        Button("Use synthetic demo") {
          model.activate(.demo("demo"))
          step = 2
        }
        if !model.helper.packaged {
          Text("This build does not contain the capture component.").foregroundStyle(.secondary)
        }
      case 2:
        Text(
          "Import or download a city database for more precise destinations. You can also continue with the available offline data."
        )
        Form { GeoSetup(model: model) }.formStyle(.grouped)
      default:
        Text(
          "NetGlobe uses your system time zone to estimate this Mac’s location. You can choose a different city."
        )
        Text(verbatim: TimeZone.current.identifier).font(.callout).foregroundStyle(.secondary)
        HomeLocationPicker(model: model)
      }
      Spacer()
      HStack {
        if step > 0 { Button("Back") { step -= 1 } }
        Spacer()
        if step != 1 || (model.source == .helper && model.frame.sourceState == 1) {
          Button(step == 3 ? String(localized: "Open NetGlobe") : String(localized: "Continue")) {
            if step == 3 { finish() } else { step += 1 }
          }.keyboardShortcut(.defaultAction).accessibilityIdentifier("onboardingContinue")
        }
      }
    }.padding(26).frame(width: 520, height: step == 2 ? 510 : 360)
      .interactiveDismissDisabled()
  }
}
