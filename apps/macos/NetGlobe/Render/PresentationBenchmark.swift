#if os(macOS)
  import AppKit
  import MetalKit

  @MainActor enum PresentationBenchmark {
    struct BenchmarkError: Error, CustomStringConvertible { let description: String }

    enum Profile: String {
      case high, medium, low, low30, auto

      var preference: String { self == .low30 ? "low" : rawValue }

      func matches(_ row: DrawSample) -> Bool {
        guard let workload = row.workload, let detail = row.detail else { return false }
        let tier = detail.tier
        switch self {
        case .high: guard tier == .high120 || tier == .high60 else { return false }
        case .medium: guard tier == .medium60 else { return false }
        case .low: guard tier == .low60 else { return false }
        case .low30: guard tier == .low30 else { return false }
        case .auto: break
        }
        let limit = tier >= .low60 ? 2_000 : 5_000
        let links = min(limit, 3_000)
        return workload.sceneSamples == tier.samples && workload.bloomLayers == tier.bloom
          && workload.configuredArcSegments == tier.segments && workload.labelsEnabled
          && workload.installedGlobeRoutes == 5_000 && workload.installedStarLinks == 3_000
          && detail.fps == tier.fps && (detail.globeRoutes == 0 || detail.globeRoutes == limit)
          && (detail.starLinks == 0 || detail.starLinks == links)
          && (row.blend != 0 || detail.globeRoutes == limit)
          && (row.blend != 1 || detail.starLinks == links)
      }
    }

    static var ownApplicationIsFrontmost: Bool {
      NSWorkspace.shared.frontmostApplication?.processIdentifier
        == ProcessInfo.processInfo.processIdentifier
    }

    static func launch() {
      let app = NSApplication.shared
      let delegate = Delegate()
      if app.activationPolicy() != .regular, !app.setActivationPolicy(.regular) {
        FileHandle.standardError.write(Data("Cannot activate the benchmark application.\n".utf8))
        return
      }
      app.delegate = delegate
      withExtendedLifetime(delegate) { app.run() }
    }

    private final class Delegate: NSObject, NSApplicationDelegate {
      func applicationDidFinishLaunching(_ notification: Notification) {
        Task { @MainActor in
          defer { NSApp.terminate(nil) }
          guard let path = ProcessInfo.processInfo.environment["NETGLOBE_BENCH_OUTPUT"],
            path.hasPrefix("/")
          else {
            FileHandle.standardError.write(
              Data("Set NETGLOBE_BENCH_OUTPUT to an output directory.\n".utf8))
            return
          }
          let dir = URL(fileURLWithPath: path, isDirectory: true)
          do {
            guard try FileManager.default.contentsOfDirectory(atPath: dir.path).isEmpty else {
              throw BenchmarkError(description: "Choose a new, empty output directory.")
            }
          } catch {
            FileHandle.standardError.write(Data(("\(error)\n").utf8))
            return
          }
          do {
            let name = ProcessInfo.processInfo.environment["NETGLOBE_BENCH_QUALITY"] ?? "high"
            guard let profile = Profile(rawValue: name) else {
              throw BenchmarkError(description: "Unknown benchmark quality")
            }
            _ = try await run(
              output: dir.appendingPathComponent("samples.json"), requireForeground: true,
              profile: profile)
          } catch {
            let message = Data((String(describing: error) + "\n").utf8)
            FileHandle.standardError.write(message)
            try? message.write(
              to: dir.appendingPathComponent("failure.txt"), options: .withoutOverwriting)
          }
        }
      }
    }

    static func run(output: URL, requireForeground: Bool, profile: Profile = .high) async throws
      -> DrawableRun
    {
      guard let screen = NSScreen.main, let device = MTLCreateSystemDefaultDevice() else {
        throw BenchmarkError(description: "A visible desktop and Metal device are required.")
      }
      let scale = screen.backingScaleFactor
      let rect = NSRect(x: 0, y: 0, width: 1600 / scale, height: 1000 / scale)
      let window = NSWindow(
        contentRect: rect, styleMask: [.titled], backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.title = "NetGlobe synthetic presentation test"
      let hostWindows =
        requireForeground
        ? []
        : NSApp.windows.filter {
          $0 !== window && $0.isVisible && $0.canBecomeMain
        }
      if !requireForeground {
        window.level = .floating
        window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        for host in hostWindows { host.orderOut(nil) }
      }
      let renderer = GlobeSurface(frame: rect, device: device)
      var windows: [AdaptiveRenderQuality.Window] = []
      renderer.benchmark = .init(lowPower: profile == .low30) { windows.append($0) }
      await renderer.waitForRenderer()
      defer {
        renderer.isPaused = true
        renderer.timingObserver = nil
        window.close()
        for host in hostWindows { host.orderFront(nil) }
      }
      if let failure = renderer.failure { throw BenchmarkError(description: failure) }
      window.contentView = renderer
      window.center()
      window.makeKeyAndOrderFront(nil)
      if requireForeground { NSApp.activate() } else { window.orderFrontRegardless() }

      let engine = EngineClient()
      let data = FileManager.default.temporaryDirectory.appendingPathComponent(
        UUID().uuidString, isDirectory: true)
      try FileManager.default.createDirectory(at: data, withIntermediateDirectories: false)
      // The engine and files belong exclusively to this synthetic run.
      defer { try? FileManager.default.removeItem(at: data) }
      do {
        try await engine.open(.demo("stress-5k"), dataDirectory: data)
        var frame = TrafficFrame()
        for _ in 0..<300 {
          if let next = await engine.frame(after: 0), next.active == 100_000,
            next.routes.count == 5_000, next.links.count == 3_000
          {
            frame = next
            break
          }
          try await Task.sleep(for: .milliseconds(100))
        }
        guard frame.sequence > 0 else {
          throw BenchmarkError(description: "Stress dimensions not reached")
        }
        if requireForeground {
          let deadline = CACurrentMediaTime() + 10
          while !(NSApp.isActive && ownApplicationIsFrontmost && window.isKeyWindow
            && window.occlusionState.contains(.visible))
          {
            guard CACurrentMediaTime() < deadline else {
              throw BenchmarkError(description: "Foreground precondition timed out")
            }
            try await Task.sleep(for: .milliseconds(50))
          }
        }
        var draws: [UInt64: DrawSample] = [:]
        var gpu: [UInt64: Double] = [:]
        var presents: [UInt64: Double] = [:]
        var producer: [UInt64: UInt64] = [frame.sequence: frame.timeUs]
        renderer.update(
          frame: frame, selection: nil, hidden: [], focused: nil, search: "", stars: false,
          paused: false, reduced: false, autoRotate: false, alternate: false, reset: 1,
          home: nil, quality: profile.preference, bloom: true, labels: true)
        var foregroundDraws = 0
        renderer.timingObserver = { [weak renderer] event in
          switch event {
          case .draw(let id, let seq, let blend, let seconds, let acquisition):
            if NSApp.isActive && window.isKeyWindow && window.occlusionState.contains(.visible) {
              foregroundDraws += 1
            }
            draws[id] = DrawSample(
              id: id, sequence: seq, blend: blend, workload: renderer?.benchmarkWorkload,
              detail: renderer?.benchmarkDetail,
              drawMs: seconds * 1000,
              acquisitionMs: acquisition * 1000)
          case .gpu(let id, let seconds):
            if seconds > 0 { gpu[id] = seconds * 1000 }
          case .presented(let id, let time):
            if time > 0 { presents[id] = time }
          }
        }
        let before = CACurrentMediaTime()
        let wallMinusMedia = Date().timeIntervalSince1970 - (CACurrentMediaTime() + before) / 2
        let started = CACurrentMediaTime()
        var sceneUpdateMs: [Double] = []
        var lastSequence = frame.sequence
        var foregroundUpdates = 0
        var updates = 0
        var active = 0
        var key = 0
        var front = 0
        var visible = 0
        var sheets = 0
        var regular = 0
        var allWorkloadsMatch = true
        let duration = profile == .auto ? 50.0 : 12.0
        while CACurrentMediaTime() - started < duration {
          updates += 1
          if NSApp.isActive { active += 1 }
          if window.isKeyWindow { key += 1 }
          if ownApplicationIsFrontmost { front += 1 }
          if window.occlusionState.contains(.visible) { visible += 1 }
          if window.attachedSheet != nil || NSApp.modalWindow != nil { sheets += 1 }
          if NSApp.activationPolicy() == .regular { regular += 1 }
          if NSApp.isActive && window.isKeyWindow { foregroundUpdates += 1 }
          if let next = await engine.frame(after: frame.sequence) { frame = next }
          allWorkloadsMatch =
            allWorkloadsMatch && frame.active == 100_000 && frame.routes.count == 5_000
          producer[frame.sequence] = frame.timeUs
          let elapsed = CACurrentMediaTime() - started
          // Exercise dense transitions, then leave a 30-window stable star-map interval for recovery.
          let stars =
            profile == .auto
            ? ((2.5..<4).contains(elapsed) || (5.5..<7).contains(elapsed)
              || (8.5..<47.5).contains(elapsed))
            : (2.5..<9.5).contains(elapsed)
          let updateStart = CACurrentMediaTime()
          renderer.update(
            frame: frame, selection: nil, hidden: [], focused: nil, search: "", stars: stars,
            paused: false, reduced: false, autoRotate: false, alternate: false, reset: 1,
            home: nil, quality: profile.preference, bloom: true, labels: true)
          if frame.sequence != lastSequence {
            sceneUpdateMs.append((CACurrentMediaTime() - updateStart) * 1000)
            lastSequence = frame.sequence
          }
          try await Task.sleep(for: .milliseconds(100))
        }
        renderer.isPaused = true
        try await Task.sleep(for: .milliseconds(300))
        renderer.timingObserver = nil
        await engine.close()

        let samples = draws.keys.sorted().map { id in
          var row = draws[id]!
          row.gpuMs = gpu[id]
          if row.gpuMs == nil { row.workload = nil }
          row.presented = presents[id].map { $0 - started }
          if let shown = presents[id], let time = producer[row.sequence], time > 0 {
            row.syntheticAgeMs = ((shown + wallMinusMedia) - Double(time) / 1_000_000) * 1000
          }
          return row
        }
        let proof =
          active == updates && key == updates && front == updates && visible == updates
          && sheets == 0 && regular == updates && foregroundDraws == draws.count && updates > 0
          && !draws.isEmpty
        let raw = DrawableRun(
          quality: profile.rawValue, qualityWindows: windows, gpu: device.name,
          drawableWidth: Int(renderer.drawableSize.width),
          drawableHeight: Int(renderer.drawableSize.height),
          displayWidth: Int(screen.frame.width * scale),
          displayHeight: Int(screen.frame.height * scale),
          displayHz: screen.maximumFramesPerSecond,
          lowPowerMode: ProcessInfo.processInfo.isLowPowerModeEnabled,
          thermalState: ProcessInfo.processInfo.thermalState.rawValue,
          hiddenTestHostWindows: hostWindows.count, sceneUpdateMs: sceneUpdateMs,
          foregroundUpdates: foregroundUpdates, updates: updates, samples: samples,
          foregroundVerified: proof, allFrames100kFlows5kRoutes: allWorkloadsMatch,
          sampler: requireForeground
            ? "application target, normal foreground window" : "XCTest host window",
          foregroundEvidence: .init(
            activeUpdates: active, keyUpdates: key, frontmostUpdates: front,
            visibleUpdates: visible, withSheetOrModal: sheets, regularUpdates: regular,
            drawsActiveKeyVisible: foregroundDraws))
        try JSONEncoder().encode(raw).write(
          to: output, options: requireForeground ? .withoutOverwriting : .atomic)
        guard (!requireForeground || proof) && allWorkloadsMatch else {
          throw BenchmarkError(
            description: "Foreground or workload precondition failed; raw samples preserved.")
        }
        guard !samples.isEmpty, samples.allSatisfy(profile.matches) else {
          throw BenchmarkError(
            description: "Incomplete requested workload on a draw. Raw samples preserved.")
        }
        return raw
      } catch {
        await engine.close()
        throw error
      }
    }
  }
  struct DrawSample: Codable {
    let id, sequence: UInt64
    let blend: Float
    var workload: GlobeSurface.RenderWorkload?
    var detail: GlobeSurface.DrawDetail?
    let drawMs, acquisitionMs: Double
    var gpuMs, presented, syntheticAgeMs: Double?
  }

  struct DrawableRun: Codable {
    struct ForegroundEvidence: Codable {
      let activeUpdates, keyUpdates, frontmostUpdates, visibleUpdates: Int
      let withSheetOrModal, regularUpdates, drawsActiveKeyVisible: Int
    }
    let quality: String
    let qualityWindows: [AdaptiveRenderQuality.Window]
    let gpu: String
    let drawableWidth, drawableHeight, displayWidth, displayHeight, displayHz: Int
    let lowPowerMode: Bool
    let thermalState: Int
    let hiddenTestHostWindows: Int
    let sceneUpdateMs: [Double]
    let foregroundUpdates, updates: Int
    let samples: [DrawSample]
    let foregroundVerified, allFrames100kFlows5kRoutes: Bool
    let sampler: String
    let foregroundEvidence: ForegroundEvidence
  }

#endif
