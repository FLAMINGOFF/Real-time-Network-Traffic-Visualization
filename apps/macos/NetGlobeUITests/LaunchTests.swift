import XCTest

final class LaunchTests: XCTestCase {
  @MainActor
  func testWindowDisplaysRustVersionAndABI() throws {
    let app = XCUIApplication()
    app.launch()

    let info = try XCTUnwrap(Bundle(for: Self.self).infoDictionary)
    let version = try XCTUnwrap(info["CFBundleShortVersionString"] as? String)
    let build = try XCTUnwrap(info["CFBundleVersion"] as? String)
    let expected = "NetGlobe \(version)+\(build) · ABI 1"
    let text = app.windows.staticTexts["coreVersion"]

    XCTAssertTrue(text.waitForExistence(timeout: 10))
    XCTAssertTrue([text.label, text.value as? String].contains(expected), text.debugDescription)
  }
}
