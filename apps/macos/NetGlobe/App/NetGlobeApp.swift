import AppKit
import Darwin
import Dispatch
import SwiftUI

@main
enum NetGlobeEntry {
  @MainActor static func main() {
    LaunchStage.point("swift_main")
    let arguments = CommandLine.arguments.dropFirst()
    if arguments.contains("--measure-presentation") {
      guard arguments.count == 1 else {
        FileHandle.standardError.write(Data("Use --measure-presentation by itself.\n".utf8))
        exit(EX_USAGE)
      }
      PresentationBenchmark.launch()
      return
    }
    guard arguments.contains("--unregister-helper") else {
      AppSignposts.beginLaunch()
      NetGlobeApp.main()
      return
    }
    Task { @MainActor in
      let helper = HelperController()
      let client = EngineClient()
      do {
        try await helper.removeService(client: client, openSession: true)
        await client.close()
        exit(0)
      } catch {
        FileHandle.standardError.write(Data((error.localizedDescription + "\n").utf8))
        await client.close()
        exit(1)
      }
    }
    dispatchMain()
  }
}

struct NetGlobeApp: App {
  @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
  @State private var model = {
    let setup = LaunchStage.begin("workspace_init")
    defer { LaunchStage.end(setup) }
    return Workspace()
  }()
  @Environment(\.openWindow) private var openWindow
  @AppStorage("ui.menuBar") private var menuBar = true

  private var menuBarInsertion: Binding<Bool> {
    // AppKit reports status-item visibility while SwiftUI updates the scene.
    // Writing the same preference schedules another update of that scene.
    Binding(
      get: { menuBar },
      set: { inserted in
        if menuBar != inserted { menuBar = inserted }
      })
  }

  var body: some Scene {
    Window("NetGlobe", id: "main") {
      MainWindow(model: model)
        .frame(minWidth: 1000, minHeight: 640)
        .onAppear {
          delegate.model = model
          delegate.reopen = { openWindow(id: "main") }
          model.notifications.openMain = {
            NSApp.activate(ignoringOtherApps: true)
            openWindow(id: "main")
          }
        }
        .task {
          // A hidden window or a non-globe tab may never receive a drawable.
          // Keep background/menu-bar sessions functional in that case.
          guard !model.started else { return }
          if model.tab == .globe || model.tab == .stars {
            do { try await Task.sleep(for: .seconds(1)) } catch { return }
          }
          model.begin()
        }
    }
    .defaultSize(width: 1280, height: 800)
    .windowResizability(.contentMinSize)
    .commands {
      CommandGroup(after: .newItem) {
        Button("Open capture…") { model.chooseReplay() }.keyboardShortcut("o")
      }
      CommandMenu("View") {
        ForEach(Array(WorkspaceTab.allCases.enumerated()), id: \.offset) { i, tab in
          Button(tab.title) { model.tab = tab }.keyboardShortcut(
            KeyEquivalent(Character(String(i + 1))))
        }
        Divider()
        Button("Reset camera") { model.cameraReset += 1 }.keyboardShortcut("r", modifiers: [])
        Button("Diagnostics") { openWindow(id: "diagnostics") }
        Button("Pause or resume animation") { model.animationPaused.toggle() }.keyboardShortcut(
          .space, modifiers: [])
      }
    }
    Settings { Preferences(model: model) }
    Window("Diagnostics", id: "diagnostics") { DiagnosticsView(model: model) }
      .defaultSize(width: 520, height: 540)
    MenuBarExtra(isInserted: menuBarInsertion) {
      Text(verbatim: model.source.title + " · " + model.status)
      Text(
        verbatim: "↑ " + Rate.string(Double(model.frame.up)) + "   ↓ "
          + Rate.string(Double(model.frame.down)))
      Divider()
      Button("Open NetGlobe") {
        NSApp.activate(ignoringOtherApps: true)
        openWindow(id: "main")
      }
      Button("View alerts (\(model.frame.alerts))") {
        model.tab = .alerts
        NSApp.activate(ignoringOtherApps: true)
        openWindow(id: "main")
      }
      SettingsLink { Text("Settings…") }
      Divider()
      Button("Quit NetGlobe") { NSApp.terminate(nil) }
    } label: {
      Label("NetGlobe", systemImage: "globe")
    }
  }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
  func applicationDidFinishLaunching(_ notification: Notification) {
    LaunchStage.point("application_finished_launching")
  }
  var model: Workspace?
  var reopen: (() -> Void)?
  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool
  {
    if !flag { reopen?() }
    return true
  }
  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    guard let model else { return .terminateNow }
    Task {
      await model.shutdown()
      sender.reply(toApplicationShouldTerminate: true)
    }
    return .terminateLater
  }
}
