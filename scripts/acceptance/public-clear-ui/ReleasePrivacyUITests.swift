import AppKit
import XCTest

final class ReleasePrivacyUITests: XCTestCase {
  @MainActor func testCancelAndConfirmClearInSyntheticDemo() throws {
    continueAfterFailure = false
    let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .deletingLastPathComponent().appendingPathComponent("isolated/NetGlobe.app")
    let bundle = try XCTUnwrap(Bundle(url: url))
    let identifier = try XCTUnwrap(bundle.bundleIdentifier)
    XCTAssertTrue(identifier.hasPrefix("io.github.flamingoff.netglobe.acceptance.clear-demo."))
    try XCTSkipIf(
      !NSRunningApplication.runningApplications(withBundleIdentifier: identifier).isEmpty,
      "The isolated test app is already running")
    let preferences = FileManager.default.temporaryDirectory.appendingPathComponent(
      UUID().uuidString)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    defer { try? FileManager.default.removeItem(at: preferences) }
    let app = XCUIApplication(url: url)
    app.launchEnvironment["CFFIXED_USER_HOME"] = preferences.path
    app.launchArguments = [
      "-onboarding.completed", "YES", "-capture.preferLocal", "NO",
      "-NGSource", "synthetic:demo", "-AppleLanguages", "(en)",
      "-ApplePersistenceIgnoreState", "YES",
    ]
    app.launch()
    defer { app.terminate() }
    let next = app.buttons["onboardingContinue"]
    if next.waitForExistence(timeout: 2) {
      next.click()
      app.buttons["Use synthetic demo"].click()
      next.click()
      next.click()
      XCTAssertFalse(next.exists)
    }
    let badge = app.descendants(matching: .any).matching(identifier: "sourceStatus").firstMatch
    XCTAssertTrue(badge.waitForExistence(timeout: 12))
    let source = [badge.label, badge.value as? String].compactMap { $0 }.joined(separator: " ")
    guard source.localizedCaseInsensitiveContains("synthetic demo") else {
      XCTFail("The source must be the in-memory synthetic demo before testing the clear dialog")
      return
    }
    app.activate()
    app.menuBars.menuBarItems["NetGlobe"].click()
    app.menuBars.menuItems["Settings…"].firstMatch.click()
    let dataTab = app.descendants(matching: .any).matching(
      NSPredicate(format: "label == %@ OR title == %@ OR identifier == %@", "Data", "Data", "Data")
    ).firstMatch
    XCTAssertTrue(dataTab.waitForExistence(timeout: 6))
    dataTab.click()
    let clear = app.buttons["Clear recorded data…"]
    XCTAssertTrue(clear.waitForExistence(timeout: 6))
    clear.click()
    let alert = app.windows["com_apple_SwiftUI_Settings_window"].sheets.firstMatch
    let cancel = alert.buttons["Cancel"]
    XCTAssertTrue(cancel.waitForExistence(timeout: 5))
    cancel.click()
    let result = app.staticTexts.matching(
      NSPredicate(
        format: "label == %@ OR value == %@", "Recorded data cleared.", "Recorded data cleared.")
    ).firstMatch
    XCTAssertFalse(result.exists)
    XCTAssertFalse(alert.exists)
    clear.click()
    let confirm = alert.buttons["Clear recorded data"]
    XCTAssertTrue(confirm.waitForExistence(timeout: 5))
    confirm.click()
    XCTAssertTrue(result.waitForExistence(timeout: 8))
  }
}
