import NetGlobeCore

import SwiftUI

struct MainWindow: View {
  @Bindable var model: Workspace
  @Environment(\.accessibilityReduceMotion) private var reduced
  @Environment(\.openSettings) private var openSettings
  @Environment(\.colorSchemeContrast) private var contrast
  @AppStorage("ui.quality") private var quality = "auto"
  @AppStorage("ui.autoRotate") private var autoRotate = true
  @AppStorage("ui.colorblind") private var alternate = false
  @AppStorage("ui.homeCity") private var homeCity = ""
  @AppStorage("onboarding.completed") private var welcomed = false
  @State private var intro = false
  @State private var hover = ""
  @State private var renderError: String?
  @FocusState private var searching: Bool

  var body: some View {
    VStack(spacing: 0) {
      if let message = model.issue {
        HStack {
          Image(systemName: "exclamationmark.triangle")
          Text(verbatim: message).textSelection(.enabled)
          Spacer()
          Button {
            model.issue = nil
          } label: {
            Image(systemName: "xmark")
          }.accessibilityLabel("Dismiss")
        }.padding(10).background(.orange.opacity(0.15))
      }
      GeometryReader { geometry in
        HStack(spacing: 0) {
          sidebar.frame(width: 228)
          Divider()
          ZStack(alignment: .trailing) {
            content.frame(maxWidth: .infinity, maxHeight: .infinity)
            if geometry.size.width < 1200 && model.inspectorVisible && model.selection != nil {
              inspector.frame(width: 275).background(.regularMaterial).shadow(radius: 10)
            }
          }
          if geometry.size.width >= 1200 && model.inspectorVisible && model.selection != nil {
            Divider()
            inspector.frame(width: 275)
          }
        }
      }
      Divider()
      ActivityBar(model: model).frame(height: 64)
    }
    .toolbar {
      ToolbarItem(placement: .navigation) {
        Menu {
          Button("Synthetic demo") { model.activate(.demo("demo")) }
          Button("Demo with alerts") { model.activate(.demo("alerts")) }
          Button("Open capture…") { model.chooseReplay() }
          Divider()
          Button("Local capture") {
            model.helper.refresh()
            if model.helper.status == .enabled { model.activate(.helper) } else { openSettings() }
          }
          #if DEBUG
            Button("Development capture helper") { model.activate(.devHelper) }
          #endif
        } label: {
          Label(model.source.title, systemImage: "waveform.path.ecg")
        }
      }
      ToolbarItemGroup {
        Picker("View", selection: $model.tab) {
          ForEach(WorkspaceTab.allCases, id: \.self) { tab in Text(tab.title).tag(tab) }
        }.pickerStyle(.segmented).accessibilityIdentifier("viewPicker")
        Picker("Time window", selection: $model.window) {
          Text("Now").tag("live")
          Text("5 min").tag("5m")
          Text("1 hour").tag("1h")
        }.fixedSize()
        HStack(spacing: 5) {
          Image(systemName: "magnifyingglass")
          TextField("Filter traffic", text: $model.filter.text).textFieldStyle(.plain)
            .focused($searching).frame(width: 105)
        }
        Button {
          model.animationPaused.toggle()
        } label: {
          Image(systemName: model.animationPaused ? "play.fill" : "pause.fill")
        }.accessibilityLabel("Pause or resume animation")
        Button {
          model.inspectorVisible.toggle()
        } label: {
          Image(systemName: "sidebar.right")
        }
        .accessibilityLabel("Toggle inspector")
      }
    }
    .background {
      Button("Search") { searching = true }.keyboardShortcut("f").opacity(0).accessibilityHidden(
        true)
    }
    .onExitCommand { model.select(nil) }
    .onChange(of: model.filter.text) { _, text in
      model.filter.offset = 0
      model.send("view.set_search", ["text": text])
    }
    .onChange(of: model.window) { _, value in model.send("view.set_window", ["window": value]) }
    .task(id: model.filter) {
      try? await Task.sleep(for: .milliseconds(200))
      if !Task.isCancelled && model.started && !model.connecting { await model.refreshFilter() }
    }
    .onAppear {
      #if DEBUG
        if UserDefaults.standard.bool(forKey: "NGResetState") { return }
      #endif
      if !welcomed { intro = true }
    }
    .sheet(isPresented: $intro) {
      Onboarding(model: model) {
        welcomed = true
        intro = false
        model.cameraReset += 1
      }
    }
    .alert(
      "Trust this app?",
      isPresented: Binding(
        get: { model.confirmNotificationTrust != nil },
        set: { if !$0 { model.confirmNotificationTrust = nil } }
      ), presenting: model.confirmNotificationTrust
    ) { alert in
      Button("Trust this app") {
        model.send("trust.add", ["scope": "app", "appId": alert.appId, "alertId": alert.id])
      }
      Button("Cancel", role: .cancel) {}
    } message: { alert in
      Text("Trust future connections from \(alert.app)?")
    }
  }

  private var inspector: some View { Inspector(model: model) }
  private var sidebar: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 12) {
        Text("Applications").font(.headline)
        ForEach(model.frame.apps) { app in
          HStack(spacing: 8) {
            Button {
              if model.hiddenApps.contains(app.id) {
                model.hiddenApps.remove(app.id)
              } else {
                model.hiddenApps.insert(app.id)
              }
            } label: {
              Image(systemName: model.hiddenApps.contains(app.id) ? "circle" : "circle.fill")
                .foregroundStyle(Palette.color(app.color, accessible: alternate))
            }.buttonStyle(.plain).accessibilityLabel("Show \(app.name) on the globe")
              .accessibilityValue(
                model.hiddenApps.contains(app.id)
                  ? String(localized: "Hidden") : String(localized: "Visible"))
            Button {
              model.select(.app(app.id))
            } label: {
              VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: app.name).lineLimit(1).fontWeight(.medium)
                Text(
                  verbatim: "↑ \(Rate.string(Double(app.up)))   ↓ \(Rate.string(Double(app.down)))"
                )
                .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                Sparkline(samples: app.spark, tint: Palette.color(app.color, accessible: alternate))
                  .frame(height: 13).accessibilityHidden(true)
              }.frame(maxWidth: .infinity, alignment: .leading)
            }.buttonStyle(.plain)
          }
          .padding(5)
          .background(model.selection == .app(app.id) ? Color.accentColor.opacity(0.12) : .clear)
          .contextMenu {
            Button("Focus this app") {
              model.filter.appId = app.id
              model.filter.offset = 0
            }
            Button("Show all apps") { model.filter.appId = nil }
          }
        }
        Divider()
        Text("Countries and regions").font(.headline)
        ForEach(model.countries) { item in
          Button {
            model.filter.country = item.iso
            model.filter.offset = 0
            model.tab = .connections
          } label: {
            HStack {
              Text(verbatim: item.name)
              Spacer()
              Text(verbatim: Rate.string(item.up + item.down)).foregroundStyle(.secondary)
            }
          }.font(.caption).buttonStyle(.plain)
        }
      }.padding(14)
    }.background(.quaternary.opacity(0.3))
  }

  @ViewBuilder private var content: some View {
    switch model.tab {
    case .globe, .stars:
      ZStack {
        Color(red: 0.025, green: 0.05, blue: 0.09)
        GlobeView(
          model: model, reducedMotion: reduced, autoRotate: autoRotate, alternate: alternate,
          quality: quality, contrast: contrast == .increased,
          home: CityCatalog.coordinate(for: homeCity), hover: $hover, renderError: $renderError)
        if let renderError {
          ContentUnavailableView(
            "Globe unavailable", systemImage: "globe", description: Text(verbatim: renderError))
        }
        VStack(alignment: .leading) {
          HStack(spacing: 22) {
            metric("Upload", model.frame.up, "arrow.up.right")
            metric("Download", model.frame.down, "arrow.down.left")
            Spacer()
            Button {
              model.cameraReset += 1
            } label: {
              Image(systemName: "scope")
            }.help("Reset camera")
          }
          Spacer()
          if !hover.isEmpty {
            Text(verbatim: hover).font(.callout).padding(7).background(
              .black.opacity(0.65), in: Capsule())
          }
          HStack {
            Text(verbatim: model.source.title + " · " + model.status)
              .accessibilityIdentifier("sourceStatus")
            Spacer()
            Text("\(model.frame.active) connections")
          }.font(.caption.monospacedDigit()).foregroundStyle(.secondary)
        }.foregroundStyle(.white).padding(18)
      }.environment(\.colorScheme, .dark)
    case .connections: ConnectionsView(model: model)
    case .alerts: AlertsView(model: model)
    }
  }

  private func metric(_ title: LocalizedStringKey, _ value: Float, _ image: String) -> some View {
    VStack(alignment: .leading, spacing: 3) {
      Label(title, systemImage: image).font(.caption).foregroundStyle(.secondary)
      Text(verbatim: Rate.string(Double(value))).font(.title3.monospacedDigit().weight(.medium))
    }
  }
}
