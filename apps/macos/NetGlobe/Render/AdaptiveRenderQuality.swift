import Foundation

/// Each step changes either the image quality or the display cadence.
enum RenderTier: Int, CaseIterable, Codable, Comparable {
  case high120, high60, medium60, low60, low30

  static func < (lhs: Self, rhs: Self) -> Bool { lhs.rawValue < rhs.rawValue }
  var fps: Int { self == .high120 ? 120 : (self == .low30 ? 30 : 60) }
  var segments: Int { self >= .low60 ? 32 : (self == .medium60 ? 48 : 64) }
  var samples: Int { self >= .low60 ? 1 : 4 }
  var bloom: Int { self >= .low60 ? 0 : (self == .medium60 ? 1 : 2) }

  var lower: Self { Self(rawValue: rawValue + 1) ?? self }
  var higher: Self { Self(rawValue: rawValue - 1) ?? self }
}

/// GPU and presentation times are measured in seconds on the monotonic media clock.
struct AdaptiveRenderQuality {
  struct Window: Codable {
    let ended: Double
    let gpuSamples, intervals: Int
    let gpuP95, intervalP95: Double
    let before, after: RenderTier
    let stableWindows: Int
  }

  private(set) var tier: RenderTier = .high60
  private(set) var epoch: UInt64 = 0
  private(set) var monitors = false
  private var preference = ""
  private var automaticTier: RenderTier = .high60
  private var ceiling: RenderTier = .high60
  private var powerFloor: RenderTier = .high120
  private var serious = false
  private var lastChange = -Double.infinity
  private var stableWindows = 0
  private var start: Double?
  private var lastPresentation: Double?
  private var gpu: [(time: Double, duration: Double)] = []
  private var intervals: [Double] = []

  mutating func configure(
    preference: String, appleGPU: Bool, displayHz: Int, lowPower: Bool, serious: Bool,
    critical: Bool, animating: Bool
  ) {
    let high: RenderTier = appleGPU && displayHz >= 120 ? .high120 : .high60
    let initial = appleGPU ? high : .medium60
    let monitor = preference == "auto" && animating && !critical && !lowPower
    let floor: RenderTier = critical || lowPower ? .low30 : .high120
    guard
      self.preference != preference || ceiling != high || self.serious != serious
        || powerFloor != floor || monitors != monitor
    else { return }
    if self.preference != preference || ceiling != high {
      automaticTier = initial
      lastChange = -.infinity
    }
    ceiling = high
    self.preference = preference
    self.serious = serious
    powerFloor = floor
    monitors = monitor
    refreshTier()
    resetSamples()
  }

  private mutating func refreshTier() {
    let requested: RenderTier
    switch preference {
    case "auto": requested = automaticTier
    case "low": requested = .low60
    case "medium": requested = .medium60
    default: requested = ceiling
    }
    tier = max(powerFloor, serious ? requested.lower : requested)
  }

  mutating func resetSamples() {
    epoch &+= 1
    stableWindows = 0
    start = nil
    lastPresentation = nil
    gpu.removeAll(keepingCapacity: true)
    intervals.removeAll(keepingCapacity: true)
  }

  mutating func recordGPU(ended: Double, duration: Double) {
    guard monitors, duration > 0, duration.isFinite, ended.isFinite else { return }
    // A drawable may never present (for example while the window is going away).
    if gpu.count >= 600 { gpu.removeFirst(300) }
    gpu.append((ended, duration))
  }

  mutating func presented(at time: Double) -> Window? {
    guard monitors, time.isFinite, time > 0 else { return nil }
    guard let previous = lastPresentation, let start else {
      self.start = time
      lastPresentation = time
      return nil
    }
    guard time > previous else { return nil }
    lastPresentation = time
    intervals.append(time - previous)
    guard time - start >= 1 else { return nil }
    let samples = gpu.filter { $0.time > start && $0.time <= time }.map(\.duration)
    gpu.removeAll { $0.time <= time }
    self.start = time
    defer { intervals.removeAll(keepingCapacity: true) }
    guard !samples.isEmpty else {
      stableWindows = 0
      return nil
    }
    func p95(_ samples: [Double]) -> Double {
      samples.sorted()[Int(ceil(0.95 * Double(samples.count))) - 1]
    }
    let before = tier
    let gpuP95 = p95(samples)
    let intervalP95 = p95(intervals)
    // The 16.7 ms display budget at 60 Hz scales to the tier's requested cadence.
    let onTime = intervalP95 <= 0.0167 * 60 / Double(tier.fps)
    let overGPU = gpuP95 > min(0.008, 0.75 / Double(tier.fps))
    let headroom = gpuP95 < 0.35 / Double(tier.higher.fps)
    stableWindows = onTime && headroom && !serious ? stableWindows + 1 : 0
    let consecutive = stableWindows
    if time - lastChange >= 10 {
      if (!onTime || overGPU) && tier < .low30 {
        automaticTier = automaticTier.lower
      } else if consecutive >= 30 && automaticTier > ceiling {
        automaticTier = automaticTier.higher
      }
      refreshTier()
    }
    let result = Window(
      ended: time, gpuSamples: samples.count, intervals: intervals.count, gpuP95: gpuP95,
      intervalP95: intervalP95, before: before, after: tier, stableWindows: consecutive)
    if tier != before {
      lastChange = time
      resetSamples()
    }
    return result
  }
}
