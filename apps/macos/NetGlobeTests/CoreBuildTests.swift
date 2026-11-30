import NetGlobeCore
import XCTest

final class CoreBuildTests: XCTestCase {
  func testRustBuildMatchesAppBundle() throws {
    let info = try XCTUnwrap(Bundle.main.infoDictionary)
    let version = try XCTUnwrap(info["CFBundleShortVersionString"] as? String)
    let build = try XCTUnwrap(info["CFBundleVersion"] as? String)

    let rustVersion = String(cString: try XCTUnwrap(ng_build_version()))
    XCTAssertEqual(rustVersion, "\(version)+\(build)")
    XCTAssertEqual(ng_abi_version(), UInt32(NG_ABI_VERSION))
  }
}
