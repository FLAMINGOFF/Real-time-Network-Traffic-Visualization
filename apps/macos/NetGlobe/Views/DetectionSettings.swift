import SwiftUI

struct TrustEditor: View {
  let model: Workspace
  let alert: AlertRow
  @Environment(\.dismiss) private var dismiss
  @State private var choice = ""
  @State private var busy = false
  @State private var issue: String?

  private struct Option: Identifiable {
    let id: String
    let title: String
    let detail: String
  }
  private var options: [Option] {
    if alert.category == "privacy" {
      guard let domain = alert.registrable else { return [] }
      return [
        Option(
          id: "trackerAllow", title: String(localized: "Allow this tracker domain"), detail: domain)
      ]
    }
    var list = [Option(id: "app", title: String(localized: "Trust this app"), detail: alert.app)]
    if let domain = alert.registrable {
      list.append(
        Option(
          id: "appDomain", title: String(localized: "Trust this app and domain"),
          detail: alert.app + " · " + domain))
      list.append(
        Option(id: "domain", title: String(localized: "Trust this domain"), detail: domain))
    }
    if let country = alert.country {
      list.append(
        Option(
          id: "appCountry", title: String(localized: "Trust this country for this app"),
          detail: alert.app + " · " + country))
    }
    if let asn = alert.asn {
      list.append(
        Option(
          id: "asn", title: String(localized: "Trust this network"), detail: "AS" + String(asn)))
    }
    if let signal = alert.primarySignal, signal != "SIGNER_CHANGED" {
      list.append(
        Option(
          id: "appSignal", title: String(localized: "Trust this signal for this app"),
          detail: alert.app + " · " + signalText(signal)))
    }
    return list
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text("Trust rule").font(.title2.bold())
      if options.isEmpty {
        Text("This alert has no registrable domain to allow.")
      } else {
        Picker("Scope", selection: $choice) {
          ForEach(options) { item in Text(verbatim: item.title).tag(item.id) }
        }
        if let pick = options.first(where: { $0.id == choice }) {
          Text(verbatim: pick.detail).textSelection(.enabled)
        }
        if let team = alert.teamId { LabeledContent("Team ID", value: team) }
      }
      if let issue { Text(verbatim: issue).foregroundStyle(.orange) }
      HStack {
        Spacer()
        Button("Cancel") { dismiss() }
        Button("Save trust rule") { save() }.keyboardShortcut(.defaultAction)
          .disabled(busy || choice.isEmpty)
      }
    }.padding(24).frame(width: 430)
      .onAppear { choice = options.first?.id ?? "" }
  }
  private func save() {
    var args: [String: Any] = ["scope": choice, "alertId": alert.id]
    if ["app", "appCountry", "appDomain", "appSignal"].contains(choice) {
      args["appId"] = alert.appId
    }
    if ["domain", "appDomain", "trackerAllow"].contains(choice) {
      args["registrable"] = alert.registrable
    }
    if choice == "appCountry" { args["country"] = alert.country }
    if choice == "asn" { args["asn"] = alert.asn }
    if choice == "appSignal" { args["signal"] = alert.primarySignal }
    do {
      let request = try JSONSerialization.data(withJSONObject: args)
      busy = true
      Task {
        defer { busy = false }
        do {
          _ = try await model.client.commandResult("trust.add", data: request)
          dismiss()
        } catch { issue = error.localizedDescription }
      }
    } catch { issue = error.localizedDescription }
  }
}

struct DetectionSettings: View {
  @Bindable var model: Workspace
  @State private var rules: [TrustEntry] = []
  @State private var lists: [TrackerListRow] = []
  @State private var learningDays = 0
  @State private var relearn = false
  @State private var issue: String?
  var body: some View {
    Section("Learning") {
      if learningDays > 0 { Text("Learning for \(learningDays) more days") }
      Button("Restart learning…") { relearn = true }
    }.confirmationDialog("Restart the learning period?", isPresented: $relearn) {
      Button("Restart learning", role: .destructive) { change("baseline.relearn", [:]) }
    }
    Section("Trust rules") {
      if rules.isEmpty { Text("No trust rules").foregroundStyle(.secondary) }
      ForEach(rules) { rule in
        HStack {
          let app = rule.appId.flatMap { id in
            model.frame.apps.first { $0.id == id }?.name ?? "#\(id)"
          }
          let details = [
            app, rule.registrable, rule.country, rule.asn.map { "AS\($0)" },
            rule.signal.map(signalText),
          ].compactMap { $0 }
          Text(verbatim: details.joined(separator: " · ")).textSelection(.enabled)
          Spacer()
          Button("Remove") { change("trust.remove", ["ruleId": rule.id]) }
        }
      }
    }
    Section("Tracker lists") {
      ForEach(lists) { list in
        HStack {
          Toggle(
            isOn: Binding(
              get: { list.enabled },
              set: { value in change("trackers.set_enabled", ["listId": list.id, "enabled": value])
              })
          ) {
            Text(verbatim: list.name)
          }
          Text("\(list.entries) entries").font(.caption).foregroundStyle(.secondary)
          if list.id != 0 && !model.subscriptions.items.contains(where: { $0.listId == list.id }) {
            Button("Remove") { change("trackers.remove", ["listId": list.id]) }
          }
        }
      }
      if let issue { Text(verbatim: issue).foregroundStyle(.orange) }
    }.task(id: model.source) {
      while !Task.isCancelled {
        await reload()
        do { try await Task.sleep(for: .seconds(3)) } catch { return }
      }
    }
  }
  private func reload() async {
    do {
      let trust = try await model.client.trustRules()
      let trackers = try await model.client.trackerLists()
      let stats = try await model.client.diagnostics()
      guard !Task.isCancelled else { return }
      rules = trust
      lists = trackers
      learningDays =
        stats.nowUs < stats.learningUntilUs
        ? Int(ceil(Double(stats.learningUntilUs - stats.nowUs) / 86_400_000_000)) : 0
    } catch { if !model.connecting && !Task.isCancelled { issue = error.localizedDescription } }
  }
  private func change(_ name: String, _ fields: [String: Any]) {
    do {
      let args = try JSONSerialization.data(withJSONObject: fields)
      Task {
        do {
          _ = try await model.client.commandResult(name, data: args)
          issue = nil
          await reload()
        } catch { issue = error.localizedDescription }
      }
    } catch { issue = error.localizedDescription }
  }
}
