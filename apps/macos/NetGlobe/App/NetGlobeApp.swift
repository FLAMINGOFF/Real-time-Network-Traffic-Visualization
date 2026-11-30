import NetGlobeCore
import SwiftUI

@main
struct NetGlobeApp: App {
  private let version = String(cString: ng_build_version())
  private let abi = ng_abi_version()

  var body: some Scene {
    Window("NetGlobe", id: "main") {
      Text(verbatim: "NetGlobe \(version) · ABI \(abi)")
        .font(.title.monospacedDigit())
        .accessibilityIdentifier("coreVersion")
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding()
    }
    .defaultSize(width: 480, height: 220)
  }
}
