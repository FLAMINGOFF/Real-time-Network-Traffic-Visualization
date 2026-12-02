import AppKit
import MetalKit
import QuartzCore
import SwiftUI

@main enum LaunchControlEntry {
  @MainActor static func main() {
    LaunchStage.point("swift_main")
    let before = CACurrentMediaTime()
    let wall = Date().timeIntervalSince1970
    FirstClear.wallMinusMedia = wall - (before + CACurrentMediaTime()) / 2
    LaunchControlApp.main()
  }
}

@MainActor private enum FirstClear {
  static var wallMinusMedia = 0.0
  static var attached = false
  static var visible = false
  static var presented = false

  static func record(_ shown: Double) {
    guard shown > 0, !presented else { return }
    presented = true
    let wall = shown + wallMinusMedia
    LaunchStage.point("first_clear_presented", at: wall)
    LaunchStage.point("drawable_presented", at: wall)
    if LaunchStage.measuring {
      FileHandle.standardOutput.write(Data("NETGLOBE_FIRST_PRESENTED \(wall)\n".utf8))
    }
  }
}

private struct LaunchControlApp: App {
  @NSApplicationDelegateAdaptor(Delegate.self) private var delegate
  @Environment(\.openWindow) private var openWindow
  @AppStorage("ui.menuBar") private var menuBar = true

  private var menuBarInsertion: Binding<Bool> {
    Binding(
      get: { menuBar },
      set: { inserted in if menuBar != inserted { menuBar = inserted } })
  }

  var body: some Scene {
    Window("NetGlobe", id: "main") {
      ClearView()
        .frame(minWidth: 1000, minHeight: 640)
        .onAppear { delegate.reopen = { openWindow(id: "main") } }
    }
    .defaultSize(width: 1280, height: 800)
    .windowResizability(.contentMinSize)
    Settings { Text("Settings") }
    Window("Diagnostics", id: "diagnostics") { Text("Diagnostics") }
      .defaultSize(width: 520, height: 540)
    MenuBarExtra(isInserted: menuBarInsertion) {
      Button("Open NetGlobe") {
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

@MainActor private final class Delegate: NSObject, NSApplicationDelegate {
  var reopen: (() -> Void)?
  func applicationDidFinishLaunching(_ notification: Notification) {
    LaunchStage.point("application_finished_launching")
  }
  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool
  {
    if !flag { reopen?() }
    return true
  }
}

private struct ClearView: NSViewRepresentable {
  func makeNSView(context: Context) -> ClearSurface {
    let creation = LaunchStage.begin("metal_device")
    let device = MTLCreateSystemDefaultDevice()
    LaunchStage.end(creation)
    return ClearSurface(frame: .zero, device: device)
  }
  func updateNSView(_ view: ClearSurface, context: Context) {}
}

@MainActor private final class ClearSurface: MTKView {
  private var queue: MTLCommandQueue?

  override init(frame: CGRect, device: MTLDevice?) {
    super.init(frame: frame, device: device)
    configure()
  }

  required init(coder: NSCoder) {
    super.init(coder: coder)
    if device == nil { device = MTLCreateSystemDefaultDevice() }
    configure()
  }

  private func configure() {
    queue = device?.makeCommandQueue()
    colorPixelFormat = .bgra8Unorm_srgb
    depthStencilPixelFormat = .invalid
    framebufferOnly = true
    clearColor = MTLClearColor(red: 0.01, green: 0.02, blue: 0.04, alpha: 1)
    preferredFramesPerSecond = 60
    isPaused = true
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    let center = NotificationCenter.default
    center.removeObserver(self, name: NSWindow.didChangeOcclusionStateNotification, object: nil)
    if let window {
      if !FirstClear.attached {
        FirstClear.attached = true
        LaunchStage.point("first_window_attached")
      }
      center.addObserver(
        self, selector: #selector(updateVisibility),
        name: NSWindow.didChangeOcclusionStateNotification, object: window)
    }
    updateVisibility()
  }

  @objc private func updateVisibility() {
    let visible = window?.occlusionState.contains(.visible) == true && !isHiddenOrHasHiddenAncestor
    if visible && !FirstClear.visible {
      FirstClear.visible = true
      LaunchStage.point("first_window_visible")
    }
    isPaused = !visible || FirstClear.presented
  }

  override func draw(_ dirtyRect: NSRect) {
    guard !isPaused, window?.occlusionState.contains(.visible) == true,
      let descriptor = currentRenderPassDescriptor, let drawable = currentDrawable,
      let command = queue?.makeCommandBuffer(),
      let encoder = command.makeRenderCommandEncoder(descriptor: descriptor)
    else { return }
    // MTKView's color attachment clears and stores this drawable. No shader or geometry is needed.
    encoder.endEncoding()
    drawable.addPresentedHandler { @Sendable [weak self] drawable in
      let shown = drawable.presentedTime
      guard shown > 0 else { return }
      Task { @MainActor in
        FirstClear.record(shown)
        self?.isPaused = true
      }
    }
    command.present(drawable)
    command.commit()
  }
}
