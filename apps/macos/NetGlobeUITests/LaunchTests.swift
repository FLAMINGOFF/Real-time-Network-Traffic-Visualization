import XCTest

final class LaunchTests: XCTestCase {
  @MainActor
  func testWelcomeCanReachDemoWithoutInstallingOrDownloading() {
    let app = XCUIApplication()
    app.launchArguments = [
      "-onboarding.completed", "NO", "-NGResetState", "NO", "-AppleLanguages", "(en)",
    ]
    app.launch()
    let next = app.buttons["onboardingContinue"]
    XCTAssertTrue(next.waitForExistence(timeout: 10))
    next.click()
    app.buttons["Use synthetic demo"].click()
    XCTAssertTrue(app.buttons["Import .mmdb…"].exists)
    next.click()
    XCTAssertTrue(app.staticTexts["Home location"].firstMatch.exists)
    next.click()
    XCTAssertTrue(
      app.descendants(matching: .any).matching(identifier: "sourceStatus").firstMatch
        .waitForExistence(timeout: 8))
  }

  @MainActor
  func testSyntheticSessionOpensGlobeConnectionsAndAlerts() throws {
    let app = XCUIApplication()
    app.launchArguments = [
      "-NGResetState", "YES", "-NGSource", "synthetic:demo", "-AppleLanguages", "(en)",
    ]
    app.launch()
    let badge = app.descendants(matching: .any).matching(identifier: "sourceStatus").firstMatch
    XCTAssertTrue(badge.waitForExistence(timeout: 10))
    XCTAssertTrue(
      [badge.label, badge.value as? String].compactMap { $0 }.contains {
        $0.contains("Synthetic demo")
      })
    let testDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    let build = testDir.deletingLastPathComponent().deletingLastPathComponent()
      .deletingLastPathComponent().appendingPathComponent("build")
    if FileManager.default.fileExists(
      atPath: build.appendingPathComponent("record-render-snapshots").path)
    {
      let ready = NSPredicate(
        format: "label CONTAINS %@ OR value CONTAINS %@", "Running", "Running")
      expectation(for: ready, evaluatedWith: badge)
      waitForExpectations(timeout: 12)
      let dir = build.appendingPathComponent("snapshots")
      try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
      try app.windows.firstMatch.screenshot().pngRepresentation.write(
        to: dir.appendingPathComponent("window.png"), options: .atomic)
    }
    app.typeKey("3", modifierFlags: .command)
    let table = app.descendants(matching: .any).matching(identifier: "connectionsTable").firstMatch
    XCTAssertTrue(table.waitForExistence(timeout: 5))
    app.typeKey("4", modifierFlags: .command)
    XCTAssertTrue(app.staticTexts["Alerts"].firstMatch.waitForExistence(timeout: 5))
  }
}
