import XCTest

@testable import NetGlobe

final class EngineClientTests: XCTestCase {
  func testFatalEngineEventIsConsumedOnceAndSeparateFromCommandErrors() {
    let messages = EngineMessages()
    messages.receive(Data(#"{"type":"source.status","data":{"state":"failed"}}"#.utf8))
    XCTAssertFalse(messages.takeFatal())
    messages.receive(
      Data(#"{"type":"engine.state","data":{"state":"failed","reason":"panic"}}"#.utf8))
    XCTAssertTrue(messages.takeFatal())
    XCTAssertFalse(messages.takeFatal())
    XCTAssertNil(messages.take())
  }

  @MainActor
  func testSyntheticSourceSuppliesRenderableArcsAndAFlowPage() async throws {
    let engine = EngineClient()
    try await engine.open(.demo("demo"))
    var sample: TrafficFrame?
    for _ in 0..<50 {
      sample = await engine.frame(after: 0)
      if sample?.routes.isEmpty == false { break }
      try await Task.sleep(for: .milliseconds(100))
    }
    let page = try await engine.flows(FlowFilter())
    var next = FlowFilter()
    next.offset = 1
    let subsequent = try await engine.flows(next, limit: 1)
    XCTAssertEqual(subsequent.snapshot, page.snapshot)
    XCTAssertEqual(subsequent.rows.first?.id, page.rows.dropFirst().first?.id)
    next.descending.toggle()
    let reordered = try await engine.flows(next, limit: 1)
    XCTAssertNotEqual(reordered.snapshot, page.snapshot)
    await engine.close()
    let frame = try XCTUnwrap(sample)
    XCTAssertFalse(frame.routes.isEmpty)
    XCTAssertFalse(frame.apps.isEmpty)
    XCTAssertGreaterThan(page.total, 0)
    XCTAssertTrue(Set(frame.routes.map(\.place)).isSubset(of: Set(frame.places.map(\.id))))
  }

  @MainActor
  func testPrivacySettingsAreConfirmedByTheEngine() async throws {
    let engine = EngineClient()
    try await engine.open(.demo("demo"))
    var requested = try await engine.settings()
    requested.recordHostnames = false
    requested.retentionDays = 0
    requested.sensitivity = "high"
    let persisted = try await engine.saveSettings(requested)
    XCTAssertEqual(requested, persisted)
    await engine.close()
  }

  @MainActor
  func testRepeatedEngineLifetime() async throws {
    let engine = EngineClient()
    for _ in 0..<100 {
      try await engine.open(.demo("demo"))
      await engine.close()
    }
  }

  func testMapOriginAndProjection() throws {
    let zero = Coordinate(latitude: 0, longitude: 0)
    XCTAssertEqual(zero.sphere.z, 1, accuracy: 0.0001)
    let camera = OrbitCamera(longitude: 0, latitude: 0, radius: 4.3)
    let box = CGRect(x: 0, y: 0, width: 600, height: 400)
    let center = try XCTUnwrap(camera.project(zero.sphere, rect: box))
    XCTAssertEqual(center.x, 300, accuracy: 0.01)
    XCTAssertEqual(center.y, 200, accuracy: 0.01)
    XCTAssertNil(camera.project(-zero.sphere, rect: box))
  }

  func testAppAndAccessibleColorsMatchTheSharedPalette() throws {
    let source = URL(fileURLWithPath: #filePath)
    let root = (0..<4).reduce(source) { path, _ in path.deletingLastPathComponent() }
    struct Colors: Decodable {
      let `default`: [String]
      let colorblind: [String]
    }
    let colors = try JSONDecoder().decode(
      Colors.self, from: Data(contentsOf: root.appendingPathComponent("assets/palette.json")))
    func values(_ strings: [String]) -> [UInt32] {
      strings.compactMap { UInt32($0.dropFirst(), radix: 16) }
    }
    XCTAssertEqual(Palette.regular, values(colors.default))
    XCTAssertEqual(Palette.accessible, values(colors.colorblind))
    XCTAssertEqual(Set(Palette.regular).count, 24)
    XCTAssertEqual(Set(Palette.accessible).count, 6)
  }
}
