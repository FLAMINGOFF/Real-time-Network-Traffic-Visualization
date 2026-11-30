import AppKit
import SwiftUI

@main
struct NetGlobeApp: App {
  @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
  @State private var model = Workspace()
  @Environment(\.openWindow) private var openWindow

  var body: some Scene {
    Window("NetGlobe", id: "main") {
      MainWindow(model: model)
        .frame(minWidth: 1000, minHeight: 640)
        .onAppear {
          delegate.model = model
          delegate.reopen = { openWindow(id: "main") }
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
        Button("Pause or resume animation") { model.animationPaused.toggle() }.keyboardShortcut(
          .space, modifiers: [])
      }
    }
    Settings { Preferences(model: model) }
  }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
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
