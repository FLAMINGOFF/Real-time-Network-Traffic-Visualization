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
    await renderer.waitForRenderer()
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
    let result = try await PresentationBenchmark.run(
      output: build.appendingPathComponent("presented-stress.json"), requireForeground: false)
    let samples = result.samples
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
