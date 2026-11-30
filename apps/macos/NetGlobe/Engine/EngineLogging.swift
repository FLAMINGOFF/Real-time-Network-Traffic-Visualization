import NetGlobeCore
import OSLog

enum EngineLogging {
  private static let logger = Logger(subsystem: "io.github.flamingoff.netglobe", category: "engine")
  private static let installed: Void = {
    ng_set_log_callback(
      nil,
      { _, level, buffer, count in
        // Forward known native messages as fixed event IDs. Raw bytes may gain private fields in later engine versions.
        if let buffer, count == 18,
          UnsafeBufferPointer(start: buffer, count: count).elementsEqual("engine call failed".utf8)
        {
          EngineLogging.logger.error("engine.ffi.failed")
        } else {
          switch level {
          case 0, 1: EngineLogging.logger.error("engine.ffi.error")
          case 2: EngineLogging.logger.warning("engine.ffi.warning")
          default: EngineLogging.logger.info("engine.ffi.event")
          }
        }
      }, 3)
  }()
  static func install() { _ = installed }
}
