import Foundation
import OSLog
import QuartzCore

@MainActor enum AppSignposts {
  nonisolated static let render = OSSignposter(
    subsystem: "io.github.flamingoff.netglobe", category: "render")
  static let app = OSSignposter(subsystem: "io.github.flamingoff.netglobe", category: "app")
  private(set) static var launch: OSSignpostIntervalState?
  private(set) static var wallMinusMedia = 0.0
  private(set) static var sawTraffic = false
  static func firstTraffic(at time: Double) {
    guard !sawTraffic else { return }
    sawTraffic = true
    LaunchStage.point("first_data_sequence_presented", at: time + wallMinusMedia)
  }
  private(set) static var sawGlobe = false
  static func firstGlobe(at time: Double) {
    guard !sawGlobe, time > 0 else { return }
    sawGlobe = true
    LaunchStage.point("first_globe_presented", at: time + wallMinusMedia)
  }
  static var observedWindow = false
  static var observedVisibleWindow = false
  static func beginLaunch() {
    let before = CACurrentMediaTime()
    let wall = Date().timeIntervalSince1970
    wallMinusMedia = wall - (before + CACurrentMediaTime()) / 2
    launch = app.beginInterval("launch", id: app.makeSignpostID())
  }
  static func didPresent(at time: Double) {
    guard let launch else { return }
    LaunchStage.point("drawable_presented", at: time + wallMinusMedia)
    app.endInterval("launch", launch)
    self.launch = nil
    if ProcessInfo.processInfo.environment["NETGLOBE_MEASURE_LAUNCH"] == "1" {
      let line = "NETGLOBE_FIRST_PRESENTED \(time + wallMinusMedia)\n"
      FileHandle.standardOutput.write(Data(line.utf8))
    }
  }
}

@MainActor final class PresentationProbe {
  struct Frame: Sendable {
    let session: Int
    let seq, timeUs: UInt64
  }
  private(set) var session = 0
  private var live = false
  private var entries: [UInt64: (presented: Double, millis: Double)] = [:]

  func reset(live: Bool) {
    session += 1
    self.live = live
    entries.removeAll(keepingCapacity: true)
  }
  func frame(_ value: TrafficFrame) -> Frame? {
    guard live, value.sourceState == 1, value.sequence > 0, value.timeUs > 0 else { return nil }
    return Frame(session: session, seq: value.sequence, timeUs: value.timeUs)
  }
  func needsDisplayTime(_ frame: Frame) -> Bool {
    frame.session == session && entries[frame.seq] == nil
  }
  func record(_ frame: Frame, presented: Double, wallMinusMedia: Double) {
    guard live, frame.session == session, presented > 0, presented.isFinite else { return }
    let delta = (presented + wallMinusMedia - Double(frame.timeUs) / 1_000_000) * 1000
    guard delta.isFinite, delta >= 0 else { return }
    if let first = entries[frame.seq], first.presented <= presented { return }
    entries[frame.seq] = (presented, delta)
    if entries.count >= 1024 {
      let cutoff = presented - 60
      entries = entries.filter { $0.value.presented >= cutoff }
      if entries.count >= 1024,
        let oldest = entries.min(by: { $0.value.presented < $1.value.presented })
      {
        entries.removeValue(forKey: oldest.key)
      }
    }
  }
  func distribution(now: Double = CACurrentMediaTime()) -> DiagnosticStats.Distribution? {
    guard live else { return nil }
    let values = entries.values.filter { $0.presented >= now - 60 && $0.presented <= now }.map(
      \.millis
    ).sorted()
    guard !values.isEmpty else { return nil }
    func percentile(_ p: Double) -> Double {
      values[max(0, Int(ceil(Double(values.count) * p)) - 1)]
    }
    return .init(p50: percentile(0.5), p95: percentile(0.95), samples: values.count)
  }
}
