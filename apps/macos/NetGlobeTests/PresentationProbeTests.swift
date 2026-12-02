import XCTest

@testable import NetGlobe

final class PresentationProbeTests: XCTestCase {
  @MainActor func testFirstDisplayBeginsInlineAndCancelsTheWatchdog() async {
    let startup = WorkspaceStartup()
    let unexpectedTimeout = expectation(description: "cancelled drawable watchdog")
    unexpectedTimeout.isInverted = true
    startup.waitForDrawable(timeout: .zero) { unexpectedTimeout.fulfill() }
    var starts = 0
    startup.begin { starts += 1 }
    XCTAssertEqual(starts, 1)
    startup.begin { starts += 1 }  // A later Metal failure or presented handler.
    XCTAssertEqual(starts, 1)
    let result = await XCTWaiter.fulfillment(of: [unexpectedTimeout], timeout: 0.05)
    XCTAssertEqual(result, .completed)
  }

  @MainActor func testMissingDrawableTimesOutOnceAndShutdownPreventsALateStart() async {
    let startup = WorkspaceStartup()
    let didStart = expectation(description: "headless workspace started")
    var starts = 0
    startup.waitForDrawable(timeout: .zero) {
      startup.begin { starts += 1 }
      didStart.fulfill()
    }
    startup.waitForDrawable(timeout: .zero) { XCTFail("armed the watchdog twice") }
    let result = await XCTWaiter.fulfillment(of: [didStart], timeout: 2)
    XCTAssertEqual(result, .completed)
    startup.begin { starts += 1 }
    XCTAssertEqual(starts, 1)

    let quitting = WorkspaceStartup()
    let unexpectedTimeout = expectation(description: "watchdog after shutdown")
    unexpectedTimeout.isInverted = true
    quitting.waitForDrawable(timeout: .zero) { unexpectedTimeout.fulfill() }
    quitting.cancel()
    quitting.begin { XCTFail("late display restarted a terminating workspace") }
    let quitResult = await XCTWaiter.fulfillment(of: [unexpectedTimeout], timeout: 0.05)
    XCTAssertEqual(quitResult, .completed)
  }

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
