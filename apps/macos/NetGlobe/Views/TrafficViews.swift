import SwiftUI

struct Sparkline: View {
  let samples: [Float]
  let tint: Color
  var body: some View {
    Canvas { ctx, size in
      guard samples.count > 1, let peak = samples.max(), peak > 0 else { return }
      var path = Path()
      for (i, v) in samples.enumerated() {
        let p = CGPoint(
          x: size.width * CGFloat(i) / CGFloat(samples.count - 1),
          y: size.height * (1 - CGFloat(max(0, v) / peak)))
        if i == 0 { path.move(to: p) } else { path.addLine(to: p) }
      }
      ctx.stroke(path, with: .color(tint), lineWidth: 1.3)
    }
  }
}

struct ActivityBar: View {
  var model: Workspace
  var body: some View {
    HStack(spacing: 14) {
      VStack(alignment: .leading) {
        Text("Activity").font(.headline)
        Text("Last 5 minutes").font(.caption).foregroundStyle(.secondary)
      }.frame(width: 120, alignment: .leading)
      Canvas { ctx, size in
        guard let last = model.history.last else { return }
        let peak = max(1, model.history.map { $0.up + $0.down }.max() ?? 1)
        var path = Path()
        let start = Double(last.id) - 299
        var previous: UInt64?
        for p in model.history {
          let x = size.width * (Double(p.id) - start) / 299
          let y = size.height * (1 - CGFloat((p.up + p.down) / peak) * 0.92)
          if let previous, p.id <= previous + 2 {
            path.addLine(to: CGPoint(x: x, y: y))
          } else {
            path.move(to: CGPoint(x: x, y: y))
          }
          if p.alert {
            ctx.fill(
              Path(ellipseIn: CGRect(x: x - 2, y: 0, width: 4, height: 4)), with: .color(.orange))
          }
          previous = p.id
        }
        ctx.stroke(path, with: .color(.teal), lineWidth: 1.8)
      }
      .accessibilityLabel("Traffic history")
      Button {
        model.tab = .alerts
      } label: {
        Label("\(model.frame.alerts)", systemImage: "bell")
      }.help("Alerts")
    }.padding(.horizontal, 16).padding(.vertical, 9)
  }
}

struct ConnectionsView: View {
  @Bindable var model: Workspace

  var body: some View {
    VStack(spacing: 0) {
      HStack {
        Text("Connections").font(.title2.weight(.semibold))
        Spacer()
        Picker("Source", selection: $model.filter.historyDays) {
          Text("Live connections").tag(nil as Int?)
          Text("Last 24 hours").tag(Optional(1))
          Text("Last 7 days").tag(Optional(7))
          Text("All history").tag(Optional(0))
        }.labelsHidden().fixedSize().onChange(of: model.filter.historyDays) { _, _ in
          model.filter.offset = 0
          model.filter.state = "all"
        }
        Picker("Protocol", selection: $model.filter.proto) {
          Text("All protocols").tag(nil as String?)
          ForEach(["TCP", "UDP", "ICMP", "OTHER"], id: \.self) {
            Text(verbatim: $0).tag(Optional($0))
          }
        }.labelsHidden().fixedSize()
        Picker("Sort by", selection: $model.filter.order) {
          Text("Rate").tag("rate")
          Text("Bytes").tag("bytes")
          Text("Last seen").tag("lastSeen")
          Text("Application").tag("app")
          Text("Host").tag("host")
          Text("Country").tag("country")
          Text("Risk").tag("risk")
        }.fixedSize().disabled(model.filter.historyDays != nil)
        Button {
          model.filter.descending.toggle()
        } label: {
          Image(systemName: model.filter.descending ? "arrow.down" : "arrow.up")
        }.help("Reverse sort").disabled(model.filter.historyDays != nil)
        Menu("Filters") {
          Picker("Connection state", selection: $model.filter.state) {
            Text("All states").tag("all")
            Text("Active").tag("active")
            Text("Ended").tag("ended")
          }.disabled(model.filter.historyDays != nil)
          Picker("Minimum risk", selection: $model.filter.minRisk) {
            Text("All levels").tag(nil as String?)
            Text("Low").tag(Optional("low"))
            Text("Medium").tag(Optional("medium"))
            Text("High").tag(Optional("high"))
          }
        }
        Menu {
          Button("Export CSV…") { model.export(format: "csv") }
          Button("Export JSON…") { model.export(format: "json") }
        } label: {
          Image(systemName: "square.and.arrow.up")
        }.help("Export connections")
      }.padding(14)
      if model.filter.country != nil || model.filter.appId != nil {
        HStack {
          Text("Filtered").foregroundStyle(.secondary)
          if let id = model.filter.appId {
            Text(verbatim: model.frame.apps.first { $0.id == id }?.name ?? String(id))
          }
          if let country = model.filter.country { Text(verbatim: country) }
          Button("Clear filters") {
            model.filter.appId = nil
            model.filter.country = nil
            model.filter.offset = 0
          }
          Spacer()
        }.padding(.horizontal, 14).padding(.bottom, 8)
      }
      if model.filter.historyDays != nil {
        HistoryChart(model: model)
        Divider()
      }
      Table(
        model.flowPage.rows,
        selection: Binding<UInt64?>(
          get: {
            if case .flow(let id) = model.selection { return id }
            return nil
          },
          set: { model.select($0.map(Selection.flow)) }
        )
      ) {
        TableColumn("Application") { row in Text(verbatim: row.app) }
        TableColumn("Destination") { row in Text(verbatim: row.endpoint).lineLimit(1) }
        TableColumn("Protocol") { row in Text(verbatim: "\(row.proto) · \(row.remotePort)") }.width(
          min: 70, ideal: 92)
        TableColumn("Upload") { row in Text(verbatim: Rate.string(row.upBps)) }.width(
          min: 65, ideal: 80)
        TableColumn("Download") { row in Text(verbatim: Rate.string(row.downBps)) }.width(
          min: 65, ideal: 80)
        TableColumn("Risk") { row in Text(verbatim: riskText(row.risk)) }.width(min: 50, ideal: 66)
      }.accessibilityIdentifier("connectionsTable")
      HStack {
        Text("\(model.flowPage.total) connections").foregroundStyle(.secondary)
        Spacer()
        Button {
          model.filter.offset = max(0, model.filter.offset - FlowFilter.pageSize)
        } label: {
          Image(systemName: "chevron.left")
        }
        .disabled(model.filter.offset == 0).help("Previous page")
        Text(verbatim: String(model.filter.offset / FlowFilter.pageSize + 1)).monospacedDigit()
        Button {
          model.filter.offset += FlowFilter.pageSize
        } label: {
          Image(systemName: "chevron.right")
        }
        .disabled(model.filter.offset + FlowFilter.pageSize >= model.flowPage.total).help(
          "Next page")
      }.padding(10)
    }
  }
}

func riskText(_ risk: String) -> String {
  switch risk.lowercased() {
  case "high": String(localized: "High")
  case "medium": String(localized: "Medium")
  case "low": String(localized: "Low")
  default: String(localized: "None")
  }
}

struct AlertsView: View {
  @Bindable var model: Workspace
  @State private var category = "all"
  @State private var state = "all"
  private var rows: [AlertRow] {
    model.alerts.filter {
      (category == "all" || $0.category == category) && (state == "all" || $0.status == state)
    }
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack {
        Text("Alerts").font(.title2.weight(.semibold))
        Spacer()
        Picker("Category", selection: $category) {
          Text("All categories").tag("all")
          Text("Security").tag("security")
          Text("Privacy").tag("privacy")
        }.fixedSize()
        Picker("Status", selection: $state) {
          Text("All states").tag("all")
          ForEach(["new", "acknowledged", "muted", "trusted"], id: \.self) {
            Text(verbatim: alertStatus($0)).tag($0)
          }
        }.fixedSize()
      }.padding(14)
      if rows.isEmpty {
        ContentUnavailableView(
          "No alerts", systemImage: "bell",
          description: Text("Alerts appear here when a connection matches a detection rule.")
        )
        .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        List(rows) { alert in
          Button {
            model.select(.alert(alert.id))
          } label: {
            HStack(spacing: 10) {
              Image(systemName: "exclamationmark.circle").foregroundStyle(.orange)
              VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: alert.app + " → " + (alert.host ?? alert.remoteIp ?? "—")).font(
                  .headline)
                Text(verbatim: alert.reasons.map(signalText).joined(separator: " · "))
                  .font(.caption).foregroundStyle(.secondary)
              }
              Spacer()
              Text(verbatim: riskText(alert.risk) + " · " + alertStatus(alert.status))
            }.contentShape(Rectangle()).padding(.vertical, 4)
          }.buttonStyle(.plain)
        }
      }
    }
  }
}

func signalText(_ id: String) -> String {
  switch id {
  case "TRACKER", "TRACKER_DOMAIN", "KNOWN_TRACKER":
    String(localized: "Domain appears in a tracker list")
  case "NEW_COUNTRY", "UNUSUAL_COUNTRY": String(localized: "Unusual destination country")
  case "NO_SNI", "TLS_NO_SNI": String(localized: "No server name observed")
  case "BACKGROUND", "BACKGROUND_PROCESS": String(localized: "Background process")
  case "SNI_IP_LITERAL": String(localized: "Server name is a literal IP address")
  case "HIGH_UPLOAD_RATIO": String(localized: "Upload volume is much higher than download volume")
  case "DIRECT_IP": String(localized: "No DNS name observed for this destination")
  case "NONSTANDARD_PORT": String(localized: "Unusual destination port")
  case "NEW_APP": String(localized: "Newly observed application")
  case "EXEC_FROM_TEMP": String(localized: "Application runs from a temporary or downloads folder")
  case "BACKGROUND_UPLOAD": String(localized: "Background upload while this Mac is idle")
  case "INVALID_SIGNATURE": String(localized: "Invalid code signature")
  case "UNSIGNED": String(localized: "Unsigned application")
  case "ADHOC_SIGNED": String(localized: "Application has an ad hoc signature")
  case "SIGNER_CHANGED": String(localized: "Application signing identity changed")
  default: id.replacingOccurrences(of: "_", with: " ").capitalized
  }
}

func alertStatus(_ raw: String) -> String {
  switch raw.lowercased() {
  case "new": String(localized: "New")
  case "acked", "acknowledged": String(localized: "Acknowledged")
  case "muted": String(localized: "Muted")
  case "trusted": String(localized: "Trusted")
  default: raw
  }
}

struct Inspector: View {
  @Bindable var model: Workspace
  @State private var extra: InspectorInfo?
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 13) {
        HStack {
          Text("Inspector").font(.headline)
          Spacer()
          Button {
            model.select(nil)
          } label: {
            Image(systemName: "xmark")
          }.buttonStyle(.plain).help("Close inspector")
        }
        Divider()
        switch model.selection {
        case .app(let id):
          if let a = model.frame.apps.first(where: { $0.id == id }) {
            Text(verbatim: a.name).font(.title2.bold())
            field("Group", a.group)
            if !a.iconPath.isEmpty { field("Path", a.iconPath) }
            counters(a.up, a.down, a.flows)
            Button("Show connections") {
              model.filter.appId = id
              model.filter.offset = 0
              model.tab = .connections
            }
          }
        case .place(let id):
          if let p = model.frame.places.first(where: { $0.id == id }) {
            Text(verbatim: p.label).font(.title2.bold())
            if p.kind < 3 {
              field("Coordinates", "\(p.coordinate.latitude), \(p.coordinate.longitude)")
            } else {
              Text("Location unavailable").foregroundStyle(.secondary)
            }
            counters(p.up, p.down, p.flows)
          }
        case .route(let id):
          if let r = model.frame.routes.first(where: { $0.id == id }) {
            let app = model.frame.apps.first { $0.id == r.app }?.name ?? "—"
            let dest = model.frame.places.first { $0.id == r.place }?.label ?? "—"
            field("Application", app)
            field("Destination", dest)
            counters(r.up, r.down, r.flows)
          }
        case .star(let id):
          if let s = model.frame.stars.first(where: { $0.id == id }) {
            Text(verbatim: s.label).font(.title2.bold())
            field("Upload", Rate.string(Double(s.up)))
            field("Download", Rate.string(Double(s.down)))
          }
        case .flow(let id):
          if let f = model.flowPage.rows.first(where: { $0.id == id }) ?? model.pinnedFlow {
            Text(verbatim: f.endpoint).font(.title3.bold())
            field("Application", f.app)
            field("Protocol", f.proto)
            field("Local endpoint", "\(f.localIp) · \(f.localPort)")
            field("Remote endpoint", "\(f.remoteIp) · \(f.remotePort)")
            if let c = f.city ?? f.country { field("Location", c) }
            if let org = f.organization { field("Network", org) }
            if let asn = f.asn { field("ASN", "AS" + String(asn)) }
            if let accuracy = f.locationAccuracyKm {
              field("Accuracy", String(format: "%.0f km", accuracy))
            }
            if f.locationUncertain == true { Text("Approximate location").foregroundStyle(.orange) }
            if let tcp = f.tcpState, f.proto == "TCP" { field("TCP state", tcp) }
            if let rtt = f.rttUs {
              field("Round-trip time", String(format: "%.1f ms", Double(rtt) / 1000))
            }
            if let proxy = f.proxyApp { field("Proxy", proxy) }
            if let signed = f.signing { field("Code signature", signed) }
            if let team = f.teamId { field("Team ID", team) }
            if let attribution = f.confidence { field("Attribution confidence", "\(attribution)%") }
            if let process = f.pid, process > 0 { field("PID", String(process)) }
            if let app = f.launchedBy { field("Launched by", app) }
            field("Upload", Rate.string(Double(f.bytesUp), perSecond: false))
            field("Download", Rate.string(Double(f.bytesDown), perSecond: false))
            field("Risk", riskText(f.risk))
            ForEach(f.reasons, id: \.self) { Text(verbatim: signalText($0)).font(.callout) }
          }
        case .alert(let id):
          if let a = model.alerts.first(where: { $0.id == id }) {
            Text(verbatim: a.app).font(.title2.bold())
            field("Destination", a.host ?? a.remoteIp ?? "—")
            field("Risk", "\(riskText(a.risk)) · \(a.score)")
            field("Status", alertStatus(a.status))
            if let hits = a.hitCount { field("Occurrences", String(hits)) }
            ForEach(a.reasons, id: \.self) { Text(verbatim: signalText($0)).font(.callout) }
            Divider()
            Button("Acknowledge") { model.send("alerts.ack", ["ids": [id]]) }
            Button("Mute for 24 hours") { model.send("alerts.mute", ["ids": [id], "hours": 24]) }
            Button("Trust…") { model.confirmNotificationTrust = a }
          }
        case nil: EmptyView()
        }
        if let extra {
          if let names = extra.hosts, !names.isEmpty {
            field("Hostnames", names.joined(separator: "\n"))
          }
          if let values = extra.asns, !values.isEmpty {
            field("Networks", values.map { "AS\($0)" }.joined(separator: ", "))
          }
          if let median = extra.medianRttUs {
            field("Median round-trip time", String(format: "%.1f ms", Double(median) / 1000))
          }
          if extra.locationUncertain == true {
            Text("Approximate location").foregroundStyle(.orange)
          }
          if let apps = extra.apps, !apps.isEmpty {
            Text("Applications").font(.headline)
            ForEach(apps) { app in Button(app.name) { model.select(.app(app.id)) } }
          }
          if let flows = extra.flows, !flows.isEmpty {
            Text("Connections").font(.headline)
            ForEach(flows) { flow in
              Button(flow.endpoint) {
                model.pinnedFlow = flow
                model.select(.flow(flow.id))
              }
              .lineLimit(1)
            }
          }
        }
      }.frame(maxWidth: .infinity, alignment: .leading).padding(16)
    }.task(id: model.selection) {
      extra = nil
      guard let selected = model.selection else { return }
      switch selected {
      case .place, .route, .star: break
      default: return
      }
      while !Task.isCancelled {
        let result = try? await model.client.inspect(selected)
        guard !Task.isCancelled && model.selection == selected else { return }
        extra = result
        do { try await Task.sleep(for: .seconds(1)) } catch { return }
      }
    }
  }
  @ViewBuilder private func counters(_ up: Float, _ down: Float, _ count: Int) -> some View {
    field("Upload", Rate.string(Double(up)))
    field("Download", Rate.string(Double(down)))
    field("Connections", String(count))
  }
  private func field(_ title: LocalizedStringKey, _ value: String) -> some View {
    VStack(alignment: .leading, spacing: 3) {
      Text(title).font(.caption).foregroundStyle(.secondary)
      Text(verbatim: value).textSelection(.enabled)
    }
  }
}
