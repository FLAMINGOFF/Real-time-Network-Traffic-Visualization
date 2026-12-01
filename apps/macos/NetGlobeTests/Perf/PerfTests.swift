import MetalKit
import XCTest

@testable import NetGlobe

final class PerfTests: XCTestCase {
  override func setUpWithError() throws {
    try super.setUpWithError()
    let repo = (0..<5).reduce(URL(fileURLWithPath: #filePath)) { path, _ in
      path.deletingLastPathComponent()
    }
    try XCTSkipUnless(
      FileManager.default.fileExists(
        atPath: repo.appendingPathComponent("build/measure-native-views").path)
        || FileManager.default.fileExists(
          atPath: repo.appendingPathComponent("build/measure-drawables").path),
      "Run make swift-bench for native view and query measurements.")
  }

  private var metrics: [XCTMetric] { [XCTClockMetric(), XCTCPUMetric(), XCTMemoryMetric()] }

  @MainActor
  private func stressFrame(_ engine: EngineClient) async throws -> TrafficFrame {
    try await engine.open(.demo("stress-5k"))
    for _ in 0..<300 {
      if let frame = await engine.frame(after: 0), frame.routes.count == 5000 {
        XCTAssertEqual(frame.active, 100_000)
        return frame
      }
      try await Task.sleep(for: .milliseconds(100))
    }
    throw EngineFailure(message: "Timed out waiting for the stress-5k frame")
  }

  @MainActor
  func testLoad500ConnectionsFrom100k() async throws {
    let engine = EngineClient()
    _ = try await stressFrame(engine)
    measureFlowPage(engine)
    await engine.close()
  }

  private func measureFlowPage(_ engine: EngineClient) {
    measure(metrics: metrics) {
      let ready = expectation(description: "Return 500 decoded live connections")
      Task {
        defer { ready.fulfill() }
        do {
          let page = try await engine.flows(FlowFilter(), limit: 500)
          XCTAssertEqual(page.rows.count, 500)
          XCTAssertEqual(page.total, 100_000)
        } catch { XCTFail(String(describing: error)) }
      }
      wait(for: [ready], timeout: 15)
    }
  }

  @MainActor
  private func renderFixture() async throws -> (GlobeSurface, TrafficFrame) {
    guard let device = MTLCreateSystemDefaultDevice() else {
      throw XCTSkip("Metal device unavailable")
    }
    let engine = EngineClient()
    let frame = try await stressFrame(engine)
    await engine.close()
    let renderer = GlobeSurface(frame: .zero, device: device)
    XCTAssertNil(renderer.failure)
    renderer.isPaused = true
    return (renderer, frame)
  }

  @MainActor
  private func update(_ renderer: GlobeSurface, _ frame: TrafficFrame) {
    renderer.update(
      frame: frame, selection: nil, hidden: [], focused: nil, search: "",
      stars: false, paused: true, reduced: false, autoRotate: false,
      alternate: false, reset: 1, home: nil)
  }

  @MainActor
  func testUploadStressInstances() async throws {
    let (renderer, initial) = try await renderFixture()
    var frame = initial
    measure(metrics: metrics) {
      frame.sequence += 1
      let route = frame.routes[0]
      frame.routes[0] = Route(
        id: route.id, app: route.app, place: route.place, up: route.up + 1,
        down: route.down, flows: route.flows, risk: route.risk)
      update(renderer, frame)
    }
  }

  @MainActor
  func testOffscreenStressGlobeWithLabels() async throws {
    let (renderer, frame) = try await renderFixture()
    update(renderer, frame)
    measure(metrics: metrics) {
      do {
        let image = try renderer.renderSnapshot(blend: 0, time: 12)
        XCTAssertEqual(image.width, 1600)
      } catch { XCTFail(String(describing: error)) }
    }
  }
  @MainActor
  func testPresentedStressFrames() async throws {
    let repo = (0..<5).reduce(URL(fileURLWithPath: #filePath)) { path, _ in
      path.deletingLastPathComponent()
    }
    let build = repo.appendingPathComponent("build")
    try XCTSkipUnless(
      FileManager.default.fileExists(
        atPath: build.appendingPathComponent("measure-drawables").path),
      "Opt in on a Mac with an active display using scripts/measure-presentation.py display.")
    guard let screen = NSScreen.main, let device = MTLCreateSystemDefaultDevice() else {
      throw XCTSkip("A visible macOS desktop and Metal device are required")
    }

    let scale = screen.backingScaleFactor
    let rect = NSRect(x: 0, y: 0, width: 1600 / scale, height: 1000 / scale)
    let window = NSWindow(contentRect: rect, styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.title = "NetGlobe synthetic presentation test"
    // An occluded window pauses the production renderer. Keep this opt-in run visible.
    window.level = .floating
    window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
    let renderer = GlobeSurface(frame: rect, device: device)
    _ = try XCTUnwrap(renderer.device)
    XCTAssertNil(renderer.failure)
    window.contentView = renderer
    window.center()
    window.makeKeyAndOrderFront(nil)
    window.orderFrontRegardless()
    // XCTest runs inside the GUI app. Its ordinary demo window would otherwise run
    // a second Metal renderer alongside the stress scene on the same GPU.
    let hostWindows = NSApp.windows.filter { $0 !== window && $0.isVisible && $0.canBecomeMain }
    for host in hostWindows { host.orderOut(nil) }
    defer {
      renderer.isPaused = true
      renderer.timingObserver = nil
      window.close()
      for host in hostWindows { host.orderFront(nil) }
    }

    let engine = EngineClient()
    var frame = try await stressFrame(engine)
    var draws: [UInt64: DrawSample] = [:]
    var gpu: [UInt64: Double] = [:]
    var presents: [UInt64: Double] = [:]
    var producer: [UInt64: UInt64] = [frame.sequence: frame.timeUs]
    renderer.update(
      frame: frame, selection: nil, hidden: [], focused: nil, search: "", stars: false,
      paused: false, reduced: false, autoRotate: false, alternate: false, reset: 1,
      home: nil, quality: "high", bloom: true, labels: true)
    renderer.timingObserver = { event in
      switch event {
      case .draw(let id, let seq, let blend, let seconds, let acquisition):
        draws[id] = DrawSample(
          id: id, sequence: seq, blend: blend, drawMs: seconds * 1000,
          acquisitionMs: acquisition * 1000)
      case .gpu(let id, let seconds):
        if seconds > 0 { gpu[id] = seconds * 1000 }
      case .presented(let id, let time):
        if time > 0 { presents[id] = time }
      }
    }
    let before = CACurrentMediaTime()
    let wallMinusMedia = Date().timeIntervalSince1970 - (CACurrentMediaTime() + before) / 2
    let started = CACurrentMediaTime()
    var sceneUpdateMs: [Double] = []
    var lastSequence = frame.sequence
    while CACurrentMediaTime() - started < 12 {
      if let next = await engine.frame(after: frame.sequence) { frame = next }
      producer[frame.sequence] = frame.timeUs
      let stars = (2.5..<9.5).contains(CACurrentMediaTime() - started)
      let updateStart = CACurrentMediaTime()
      renderer.update(
        frame: frame, selection: nil, hidden: [], focused: nil, search: "", stars: stars,
        paused: false, reduced: false, autoRotate: false, alternate: false, reset: 1,
        home: nil, quality: "high", bloom: true, labels: true)
      if frame.sequence != lastSequence {
        sceneUpdateMs.append((CACurrentMediaTime() - updateStart) * 1000)
        lastSequence = frame.sequence
      }
      try await Task.sleep(for: .milliseconds(100))
    }
    renderer.isPaused = true
    try await Task.sleep(for: .milliseconds(300))
    await engine.close()

    let samples = draws.keys.sorted().map { id in
      var row = draws[id]!
      row.gpuMs = gpu[id]
      row.presented = presents[id].map { $0 - started }
      if let shown = presents[id], let time = producer[row.sequence], time > 0 {
        row.syntheticAgeMs = ((shown + wallMinusMedia) - Double(time) / 1_000_000) * 1000
      }
      return row
    }
    let raw = DrawableRun(
      gpu: device.name, drawableWidth: Int(renderer.drawableSize.width),
      drawableHeight: Int(renderer.drawableSize.height),
      displayWidth: Int(screen.frame.width * scale),
      displayHeight: Int(screen.frame.height * scale),
      displayHz: screen.maximumFramesPerSecond,
      lowPowerMode: ProcessInfo.processInfo.isLowPowerModeEnabled,
      thermalState: ProcessInfo.processInfo.thermalState.rawValue,
      hiddenTestHostWindows: hostWindows.count, sceneUpdateMs: sceneUpdateMs, samples: samples)
    let data = try JSONEncoder().encode(raw)
    try data.write(to: build.appendingPathComponent("presented-stress.json"), options: .atomic)
    XCTAssertGreaterThan(samples.filter { $0.presented != nil }.count, 30)
    XCTAssertGreaterThan(samples.filter { $0.gpuMs != nil }.count, 30)
    for group in [
      samples.filter { $0.blend == 0 }, samples.filter { $0.blend == 1 },
      samples.filter { $0.blend > 0 && $0.blend < 1 },
    ] {
      XCTAssertGreaterThan(group.filter { $0.presented != nil }.count, 30)
    }
  }

}

private struct DrawSample: Codable {
  let id, sequence: UInt64
  let blend: Float
  let drawMs, acquisitionMs: Double
  var gpuMs, presented, syntheticAgeMs: Double?
}

private struct DrawableRun: Codable {
  let gpu: String
  let drawableWidth, drawableHeight, displayWidth, displayHeight, displayHz: Int
  let lowPowerMode: Bool
  let thermalState: Int
  let hiddenTestHostWindows: Int
  let sceneUpdateMs: [Double]
  let samples: [DrawSample]
}
