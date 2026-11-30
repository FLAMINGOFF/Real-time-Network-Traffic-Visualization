import XCTest

@testable import NetGlobe

final class PresentationProbeTests: XCTestCase {
  @MainActor func testCountsFirstActualPresentationOfEachLiveFrame() throws {
    let probe = PresentationProbe()
    var frame = TrafficFrame(sequence: 1, timeUs: 1_000_000, sourceState: 1)
    XCTAssertNil(probe.frame(frame))
    probe.reset(live: true)
    let first = try XCTUnwrap(probe.frame(frame))
    probe.record(first, presented: 0, wallMinusMedia: -10)
    XCTAssertTrue(probe.needsDisplayTime(first))
    probe.record(first, presented: 11.030, wallMinusMedia: -10)
    probe.record(first, presented: 11.020, wallMinusMedia: -10)
    probe.record(first, presented: 11.050, wallMinusMedia: -10)
    XCTAssertFalse(probe.needsDisplayTime(first))
    frame.sequence = 2
    frame.timeUs = 2_000_000
    let second = try XCTUnwrap(probe.frame(frame))
    probe.record(second, presented: 12.040, wallMinusMedia: -10)
    let stats = try XCTUnwrap(probe.distribution(now: 13))
    XCTAssertEqual(stats.samples, 2)
    XCTAssertEqual(try XCTUnwrap(stats.p50), 20, accuracy: 0.001)
    XCTAssertEqual(try XCTUnwrap(stats.p95), 40, accuracy: 0.001)
    XCTAssertEqual(probe.distribution(now: 72)?.samples, 1)
    probe.reset(live: true)
    probe.record(second, presented: 13, wallMinusMedia: -10)
    XCTAssertNil(probe.distribution(now: 13))
    probe.reset(live: false)
    XCTAssertNil(probe.frame(frame))
  }
}
