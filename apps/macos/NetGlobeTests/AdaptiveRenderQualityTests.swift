import XCTest

@testable import NetGlobe

final class AdaptiveRenderQualityTests: XCTestCase {
  private func configure(
    _ control: inout AdaptiveRenderQuality, _ mode: String = "auto", hz: Int = 60,
    apple: Bool = true, power: Bool = false, serious: Bool = false, critical: Bool = false,
    animating: Bool = true
  ) {
    control.configure(
      preference: mode, appleGPU: apple, displayHz: hz, lowPower: power, serious: serious,
      critical: critical, animating: animating)
  }

  // Advance with real elapsed seconds. Cross a 1 s window at both 30 Hz and 60 Hz.
  private func advance(
    _ control: inout AdaptiveRenderQuality, clock: inout Double, gpu: Double,
    interval: Double = 1.0 / 60, seconds: Double
  ) -> [AdaptiveRenderQuality.Window] {
    var windows: [AdaptiveRenderQuality.Window] = []
    let end = clock + seconds
    while clock < end {
      clock += interval
      control.recordGPU(ended: clock - 0.0001, duration: gpu)
      if let window = control.presented(at: clock) { windows.append(window) }
    }
    return windows
  }

  func testOverBudgetGPUOrDisplayDowngradesOneStepAfterAFullWindow() {
    for (gpu, cadence) in [(0.009, 1.0 / 60), (0.004, 1.0 / 30)] {
      var control = AdaptiveRenderQuality()
      var clock = 1.0
      configure(&control)
      XCTAssertTrue(
        advance(&control, clock: &clock, gpu: gpu, interval: cadence, seconds: 0.8).isEmpty)
      XCTAssertEqual(control.tier, .high60)
      let decisions = advance(&control, clock: &clock, gpu: gpu, interval: cadence, seconds: 0.5)
      XCTAssertEqual(decisions.first?.after, .medium60)
      _ = advance(&control, clock: &clock, gpu: gpu, interval: cadence, seconds: 8)
      XCTAssertEqual(control.tier, .medium60)
    }
  }

  func testRecoveryRequiresThirtyConsecutiveHeadroomWindowsAndCannotExceedDisplayCeiling() {
    var control = AdaptiveRenderQuality()
    var clock = 1.0
    configure(&control)
    _ = advance(&control, clock: &clock, gpu: 0.009, seconds: 2)
    XCTAssertEqual(control.tier, .medium60)
    _ = advance(&control, clock: &clock, gpu: 0.003, seconds: 23)
    _ = advance(&control, clock: &clock, gpu: 0.007, seconds: 2)
    _ = advance(&control, clock: &clock, gpu: 0.003, seconds: 23)
    XCTAssertEqual(control.tier, .medium60)
    let windows = advance(&control, clock: &clock, gpu: 0.003, seconds: 12)
    XCTAssertEqual(windows.first { $0.before != $0.after }?.stableWindows, 30)
    XCTAssertEqual(control.tier, .high60)
  }

  func testDisplayBudgetScalesAtThirtyHzAndLowPowerDoesNotLearn() {
    var control = AdaptiveRenderQuality()
    var clock = 1.0
    configure(&control)
    _ = advance(&control, clock: &clock, gpu: 0.012, seconds: 38)
    XCTAssertEqual(control.tier, .low30)
    _ = advance(&control, clock: &clock, gpu: 0.003, interval: 1.0 / 30, seconds: 34)
    XCTAssertEqual(control.tier, .low60)
    configure(&control, power: true)
    XCTAssertFalse(control.monitors)
    XCTAssertEqual(control.tier, .low30)
    XCTAssertTrue(advance(&control, clock: &clock, gpu: 0.002, seconds: 36).isEmpty)
    configure(&control)
    XCTAssertEqual(control.tier, .low60)
  }

  func testFixedQualityAndHardwareThermalAndPausePolicies() {
    var control = AdaptiveRenderQuality()
    configure(&control, hz: 120)
    XCTAssertEqual(control.tier, .high120)
    configure(&control, "high", hz: 120, serious: true)
    XCTAssertEqual(control.tier, .high60)
    configure(&control, "medium")
    XCTAssertFalse(control.monitors)
    XCTAssertEqual(control.tier, .medium60)
    configure(&control, "low", critical: true)
    XCTAssertEqual(control.tier, .low30)
    configure(&control, apple: false)
    XCTAssertEqual(control.tier, .medium60)
    configure(&control, apple: false, animating: false)
    XCTAssertFalse(control.monitors)
  }

  func testAnIsolatedMissAndStaleOrUnpresentedFramesDoNotTriggerADowngrade() {
    var control = AdaptiveRenderQuality()
    var clock = 1.0
    configure(&control)
    _ = advance(&control, clock: &clock, gpu: 0.004, seconds: 0.5)
    _ = advance(&control, clock: &clock, gpu: 0.040, interval: 1.0 / 30, seconds: 0.01)
    let windows = advance(&control, clock: &clock, gpu: 0.004, seconds: 1)
    XCTAssertEqual(windows.first?.gpuP95, 0.004)
    XCTAssertEqual(control.tier, .high60)
    let epoch = control.epoch
    control.resetSamples()
    XCTAssertNotEqual(control.epoch, epoch)
    XCTAssertNil(control.presented(at: clock + 300))
    XCTAssertNil(control.presented(at: clock + 299))
    XCTAssertNil(control.presented(at: clock + 301))
    XCTAssertEqual(control.tier, .high60)
  }
}
