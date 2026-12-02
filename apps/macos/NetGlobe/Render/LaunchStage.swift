import Foundation
import OSLog

enum LaunchStage {
  static let log = OSSignposter(subsystem: "io.github.flamingoff.netglobe", category: "startup")
  static let measuring = ProcessInfo.processInfo.environment["NETGLOBE_MEASURE_LAUNCH"] == "1"

  struct Interval {
    let name: StaticString
    let id: OSSignpostID
    let state: OSSignpostIntervalState
  }

  static func begin(_ name: StaticString) -> Interval {
    let id = log.makeSignpostID()
    let state = log.beginInterval(name, id: id)
    emit(name, "begin", id)
    return Interval(name: name, id: id, state: state)
  }

  static func end(_ interval: Interval) {
    log.endInterval(interval.name, interval.state)
    emit(interval.name, "end", interval.id)
  }

  static func point(_ name: StaticString, at wall: Double = Date().timeIntervalSince1970) {
    log.emitEvent(name)
    emit(name, "point", .exclusive, at: wall)
  }

  private static func emit(
    _ name: StaticString, _ edge: String, _ id: OSSignpostID,
    at wall: Double = Date().timeIntervalSince1970
  ) {
    guard measuring else { return }
    let line = "NETGLOBE_LAUNCH_STAGE \(name) \(edge) \(wall) \(id.rawValue)\n"
    FileHandle.standardOutput.write(Data(line.utf8))
  }
}
