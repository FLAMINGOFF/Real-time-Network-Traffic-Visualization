import XCTest

final class LaunchTests: XCTestCase {
  @MainActor
  func testSyntheticSessionOpensGlobeConnectionsAndAlerts() {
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
    app.typeKey("3", modifierFlags: .command)
    let table = app.descendants(matching: .any).matching(identifier: "connectionsTable").firstMatch
    XCTAssertTrue(table.waitForExistence(timeout: 5))
    app.typeKey("4", modifierFlags: .command)
    XCTAssertTrue(app.staticTexts["Alerts"].firstMatch.waitForExistence(timeout: 5))
  }
}
