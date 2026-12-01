import MetalKit
import SwiftUI
import simd

private struct Uniforms {
  var rotation, lens, screen, options, starView: SIMD4<Float>
}

struct GlobeView: NSViewRepresentable {
  let model: Workspace
  let reducedMotion: Bool
  let autoRotate: Bool
  let alternate: Bool
  let quality: String
  let contrast: Bool
  let bloom: Bool
  let labels: Bool
  let home: Coordinate?
  @Binding var hover: String
  @Binding var renderError: String?

  func makeNSView(context: Context) -> GlobeSurface {
    let surface = GlobeSurface(frame: .zero, device: MTLCreateSystemDefaultDevice())
    surface.onPick = { model.select($0) }
    surface.onHover = { hover = $0 }
    if let failure = surface.failure {
      Task { @MainActor in renderError = failure }
    }
    return surface
  }

  func updateNSView(_ surface: GlobeSurface, context: Context) {
    surface.probe = model.presentation
    surface.liveFrame = model.presentation.frame(model.frame)
    let focus: UInt32?
    if case .app(let id) = model.selection { focus = id } else { focus = model.filter.appId }
    surface.update(
      frame: model.frame, selection: model.selection, hidden: model.hiddenApps,
      focused: focus, search: model.filter.text, stars: model.tab == .stars,
      paused: model.animationPaused, reduced: reducedMotion, autoRotate: autoRotate,
      alternate: alternate, reset: model.cameraReset, home: home, quality: quality,
      contrast: contrast, bloom: bloom, labels: labels)
  }
}

@MainActor
final class GlobeSurface: MTKView {
  enum TimingEvent: Sendable {
    case draw(UInt64, UInt64, Float, Double)
    case gpu(UInt64, Double)
    case presented(UInt64, Double)
  }
  // The performance XCTest attaches this observer only for its own visible window.
  var timingObserver: (@MainActor @Sendable (TimingEvent) -> Void)?
  private var measuredDraw: UInt64 = 0

  private struct SceneKey: Equatable {
    let seq: UInt64
    let selection: Selection?
    let hidden: Set<UInt32>
    let focus: UInt32?
    let search: String
    let alternate: Bool
    let home: Coordinate?
  }
  private var key: SceneKey?
  private var camera = OrbitCamera()
  private var resetKey = -1
  private var tracked: NSTrackingArea?
  private var startPoint = CGPoint.zero
  private var dragged = false
  private var lastInput = ProcessInfo.processInfo.systemUptime
  private var lastDraw = ProcessInfo.processInfo.systemUptime
  private var clock: Float = 0
  private var velocity = SIMD2<Float>.zero
  private var focusTarget: SIMD2<Float>?
  private var stars = false
  private var blend: Float = 0
  private var phase: Float = 0
  private var starTarget: SIMD2<Float>?
  private var animationStopped = false
  private var reduced = false
  private var autoRotate = true
  private var arcSegments = 64
  private var samples = 1
  private var bloomLevels = 2
  private var automatic = false
  private var adaptiveTier = -1
  private var lastAdjustment = 0.0
  private var gpuSampleCount = 0
  private var gpuTimes: [(time: Double, duration: Double)] = []
  private var highContrast = false
  private var scene: SceneGeometry?
  private var commandQueue: MTLCommandQueue?
  private struct Pipelines {
    let globe, routes, points: MTLRenderPipelineState
  }
  private var pipelines: [Int: Pipelines] = [:]
  private var post: GlobePostProcessing?
  private var labelRenderer: GlobeLabels?
  private var drawLabels = true
  private var hovered: Selection?
  private var globeDepth: MTLDepthStencilState?
  private var overlayDepth: MTLDepthStencilState?
  private var texture: MTLTexture?
  private var routeBuffer: MTLBuffer?
  private var pointBuffer: MTLBuffer?
  var failure: String?
  var onPick: ((Selection?) -> Void)?
  var onHover: ((String) -> Void)?
  weak var probe: PresentationProbe?
  var liveFrame: PresentationProbe.Frame?

  override init(frame: CGRect, device: MTLDevice?) {
    super.init(frame: frame, device: device)
    configure(device)
  }

  required init(coder: NSCoder) {
    super.init(coder: coder)
    if device == nil { device = MTLCreateSystemDefaultDevice() }
    configure(device)
  }

  private func configure(_ device: MTLDevice?) {
    isPaused = true
    colorPixelFormat = .bgra8Unorm_srgb
    depthStencilPixelFormat = .invalid
    clearColor = MTLClearColor(red: 0.01, green: 0.02, blue: 0.04, alpha: 1)
    preferredFramesPerSecond = 60
    setAccessibilityElement(true)
    setAccessibilityRole(.group)
    setAccessibilityLabel(String(localized: "Network globe"))
    setAccessibilityHelp(
      String(localized: "Use the Connections view for an accessible traffic table."))
    guard let device, let library = device.makeDefaultLibrary(),
      let map = Bundle.main.url(forResource: "earth-mask", withExtension: "png")
    else {
      failure = String(localized: "Metal or map resources are unavailable.")
      return
    }
    do {
      commandQueue = device.makeCommandQueue()
      texture = try MTKTextureLoader(device: device).newTexture(
        URL: map,
        options: [
          .SRGB: false, .origin: MTKTextureLoader.Origin.topLeft.rawValue,
        ])
      func pipeline(_ vertex: String, _ fragment: String, samples: Int, blend: Bool) throws
        -> MTLRenderPipelineState
      {
        let p = MTLRenderPipelineDescriptor()
        p.vertexFunction = library.makeFunction(name: vertex)
        p.fragmentFunction = library.makeFunction(name: fragment)
        p.depthAttachmentPixelFormat = .depth32Float
        p.rasterSampleCount = samples
        let attachment = p.colorAttachments[0]!
        attachment.pixelFormat = .rgba16Float
        attachment.isBlendingEnabled = blend
        attachment.sourceRGBBlendFactor = .one
        attachment.destinationRGBBlendFactor = .oneMinusSourceAlpha
        attachment.sourceAlphaBlendFactor = .one
        attachment.destinationAlphaBlendFactor = .oneMinusSourceAlpha
        return try device.makeRenderPipelineState(descriptor: p)
      }
      for count in [1, 4] where device.supportsTextureSampleCount(count) {
        pipelines[count] = try Pipelines(
          globe: pipeline("skyVertex", "skyFragment", samples: count, blend: false),
          routes: pipeline("routeVertex", "routeFragment", samples: count, blend: true),
          points: pipeline("nodeVertex", "nodeFragment", samples: count, blend: true))
      }
      post = try GlobePostProcessing(device: device, library: library)
      labelRenderer = try GlobeLabels(device: device, library: library)
      let depth = MTLDepthStencilDescriptor()
      depth.depthCompareFunction = .always
      depth.isDepthWriteEnabled = true
      globeDepth = device.makeDepthStencilState(descriptor: depth)
      depth.depthCompareFunction = .lessEqual
      depth.isDepthWriteEnabled = false
      overlayDepth = device.makeDepthStencilState(descriptor: depth)
    } catch { failure = error.localizedDescription }
  }

  override var acceptsFirstResponder: Bool { true }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    let center = NotificationCenter.default
    center.removeObserver(self, name: NSWindow.didChangeOcclusionStateNotification, object: nil)
    if let window {
      center.addObserver(
        self, selector: #selector(updateVisibility),
        name: NSWindow.didChangeOcclusionStateNotification, object: window)
    }
    updateVisibility()
  }

  override func viewDidHide() {
    super.viewDidHide()
    updateVisibility()
  }

  override func viewDidUnhide() {
    super.viewDidUnhide()
    updateVisibility()
  }

  @objc private func updateVisibility() {
    let visible = window?.occlusionState.contains(.visible) == true && !isHiddenOrHasHiddenAncestor
    if isPaused == visible {
      lastDraw = ProcessInfo.processInfo.systemUptime
      isPaused = !visible
    }
  }

  func update(
    frame: TrafficFrame, selection: Selection?, hidden: Set<UInt32>, focused: UInt32?,
    search: String, stars: Bool, paused: Bool, reduced: Bool, autoRotate: Bool,
    alternate: Bool, reset: Int, home: Coordinate?, quality: String = "high",
    contrast: Bool = false, bloom: Bool = true, labels: Bool = true
  ) {
    self.stars = stars
    drawLabels = labels
    animationStopped = paused
    self.reduced = reduced
    self.autoRotate = autoRotate
    highContrast = contrast
    let hz = window?.screen?.maximumFramesPerSecond ?? 60
    let fast = hz >= 120 && device?.supportsFamily(.apple7) == true
    if adaptiveTier < 0 {
      adaptiveTier = fast ? 0 : (device?.supportsFamily(.apple7) == true ? 1 : 2)
    }
    automatic = quality == "auto"
    var tier =
      automatic ? adaptiveTier : (quality == "low" ? 3 : (quality == "medium" ? 2 : (fast ? 0 : 1)))
    let process = ProcessInfo.processInfo
    if process.thermalState == .serious { tier = min(4, tier + 1) }
    if process.isLowPowerModeEnabled || process.thermalState == .critical { tier = 4 }
    arcSegments = tier >= 3 ? 32 : (tier == 2 ? 48 : 64)
    samples = tier < 3 && pipelines[4] != nil ? 4 : 1
    bloomLevels = (contrast || !bloom || tier >= 3) ? 0 : (tier == 2 ? 1 : 2)
    let targetFPS =
      (paused || reduced) ? 20 : (tier >= 4 ? 30 : (tier == 0 && fast ? 120 : 60))
    if preferredFramesPerSecond != targetFPS { preferredFramesPerSecond = targetFPS }
    if frame.sequence > 0 && resetKey != reset {
      resetKey = reset
      let origin = home ?? frame.home
      camera.latitude = origin.latitude * .pi / 180
      camera.longitude = origin.longitude * .pi / 180
      camera.radius = 4.3
      camera.starPan = .zero
      camera.starRadius = 5
      starTarget = nil
      velocity = .zero
      focusTarget = nil
    }
    let next = SceneKey(
      seq: frame.sequence, selection: selection, hidden: hidden, focus: focused,
      search: search, alternate: alternate, home: home)
    guard next != key else { return }
    let uploadInterval = AppSignposts.render.beginInterval(
      "upload", id: AppSignposts.render.makeSignpostID())
    defer { AppSignposts.render.endInterval("upload", uploadInterval) }
    key = next
    let geometry = SceneGeometry(
      frame: frame, hidden: hidden, focused: focused, selection: selection,
      alternate: alternate, search: search, homeOverride: home)
    scene = geometry
    func upload<T>(_ array: [T]) -> MTLBuffer? {
      array.withUnsafeBytes { bytes in
        guard let device, let pointer = bytes.baseAddress, !bytes.isEmpty else { return nil }
        let options: MTLResourceOptions =
          device.hasUnifiedMemory ? .storageModeShared : .storageModeManaged
        let buffer = device.makeBuffer(bytes: pointer, length: bytes.count, options: options)
        if buffer?.storageMode == .managed { buffer?.didModifyRange(0..<bytes.count) }
        return buffer
      }
    }
    routeBuffer = upload(geometry.routes)
    pointBuffer = upload(geometry.nodes)
  }

  override func draw(_ dirtyRect: NSRect) {
    let observer = timingObserver
    let started = observer == nil ? 0 : CACurrentMediaTime()
    guard let pass = currentRenderPassDescriptor, let drawable = currentDrawable,
      let command = commandQueue?.makeCommandBuffer()
    else { return }
    let draw = AppSignposts.render.beginInterval("draw", id: AppSignposts.render.makeSignpostID())
    defer { AppSignposts.render.endInterval("draw", draw) }
    let now = ProcessInfo.processInfo.systemUptime
    let dt = Float(min(0.1, now - lastDraw))
    lastDraw = now
    let goal: Float = stars ? 1 : 0
    let step = dt / (reduced ? 0.3 : 1.2)
    phase = animationStopped ? goal : (stars ? min(1, phase + step) : max(0, phase - step))
    blend =
      reduced ? phase : (phase < 0.5 ? 4 * phase * phase * phase : 1 - pow(-2 * phase + 2, 3) / 2)
    if !animationStopped && !reduced {
      clock += dt
      if let target = focusTarget {
        let angle = atan2(sin(target.x - camera.longitude), cos(target.x - camera.longitude))
        camera.longitude += angle * min(1, dt * 7)
        camera.latitude += (target.y - camera.latitude) * min(1, dt * 7)
        if abs(angle) + abs(target.y - camera.latitude) < 0.003 { focusTarget = nil }
      } else if stars, let target = starTarget {
        let delta = target - camera.starPan
        camera.starPan += delta * min(1, dt * 12)
        if abs(delta.x) + abs(delta.y) < 0.001 { starTarget = nil }
      } else if !dragged && phase == 0 {
        camera.longitude += velocity.x * dt
        camera.latitude = max(-1.52, min(1.52, camera.latitude + velocity.y * dt))
        velocity *= exp(-5 * dt)
        if autoRotate && !stars && now - lastInput > 30 { camera.longitude += dt * 0.035 }
      }
    }
    guard
      encode(
        command: command, pass: pass, size: drawableSize,
        scale: Float(window?.backingScaleFactor ?? 1),
        blend: blend, time: clock)
    else { return }
    let frameForProbe = liveFrame.flatMap { probe?.needsDisplayTime($0) == true ? $0 : nil }
    if frameForProbe != nil || (AppSignposts.launch != nil && (key?.seq ?? 0) > 0) {
      let currentProbe = probe
      drawable.addPresentedHandler { @Sendable presented in
        let timestamp = presented.presentedTime
        guard timestamp > 0 else { return }
        Task { @MainActor in
          AppSignposts.didPresent(at: timestamp)
          if let frameForProbe {
            currentProbe?.record(
              frameForProbe, presented: timestamp, wallMinusMedia: AppSignposts.wallMinusMedia)
          }
        }
      }
    }
    if let observer {
      measuredDraw &+= 1
      let id = measuredDraw
      drawable.addPresentedHandler { @Sendable drawable in
        let time = drawable.presentedTime
        Task { @MainActor in observer(.presented(id, time)) }
      }
      command.addCompletedHandler { @Sendable command in
        let time = command.gpuEndTime - command.gpuStartTime
        Task { @MainActor in observer(.gpu(id, time)) }
      }
    }
    command.present(drawable)
    if automatic {
      gpuSampleCount += 1
      if gpuSampleCount % 4 == 0 {
        command.addCompletedHandler { @Sendable [weak self] completed in
          let duration = completed.gpuEndTime - completed.gpuStartTime
          if duration > 0 { Task { @MainActor in self?.recordGPU(duration) } }
        }
      }
    }
    command.commit()
    if let observer {
      observer(.draw(measuredDraw, key?.seq ?? 0, blend, CACurrentMediaTime() - started))
    }
  }

  private func recordGPU(_ duration: Double) {
    let now = ProcessInfo.processInfo.systemUptime
    gpuTimes.append((now, duration))
    gpuTimes.removeAll { now - $0.time > 31 }
    guard !reduced && !animationStopped && now - lastAdjustment >= 10, let first = gpuTimes.first
    else {
      return
    }
    let hz = window?.screen?.maximumFramesPerSecond ?? 60
    func p95(_ seconds: Double) -> Double {
      let recent = gpuTimes.filter { now - $0.time <= seconds }.map(\.duration).sorted()
      return recent[Int(Double(recent.count - 1) * 0.95)]
    }
    if adaptiveTier < 4, now - first.time >= 5,
      p95(5) > 0.75 / Double(max(1, preferredFramesPerSecond))
    {
      adaptiveTier += 1
      lastAdjustment = now
    } else if adaptiveTier > (hz >= 120 && device?.supportsFamily(.apple7) == true ? 0 : 1),
      now - first.time >= 30, ProcessInfo.processInfo.thermalState != .serious,
      p95(30) < 0.35 / Double(adaptiveTier == 1 ? 120 : 60)
    {
      adaptiveTier -= 1
      lastAdjustment = now
    }
  }

  private func encode(
    command: MTLCommandBuffer, pass: MTLRenderPassDescriptor, size: CGSize, scale: Float,
    blend: Float, time: Float
  ) -> Bool {
    guard let pipeline = pipelines[samples], let texture, let post,
      let target = pass.colorAttachments[0].texture,
      let scenePass = post.begin(
        width: target.width, height: target.height, samples: samples, bloomLevels: bloomLevels),
      let encoder = command.makeRenderCommandEncoder(descriptor: scenePass)
    else { return false }
    var uniforms = Uniforms(
      rotation: camera.rotation,
      lens: SIMD4(
        Float(size.width / max(1, size.height)),
        camera.radius * (1 - blend) + camera.starRadius * blend, OrbitCamera.tangent, blend),
      screen: SIMD4(
        Float(size.width), Float(size.height), scale, time),
      options: SIMD4(Float(arcSegments), highContrast ? 1 : 0, reduced ? 1 : 0, 0),
      starView: SIMD4(camera.starPan.x, camera.starPan.y, 0, 0))
    encoder.setVertexBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 0)
    encoder.setFragmentBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 0)
    encoder.setRenderPipelineState(pipeline.globe)
    encoder.setDepthStencilState(globeDepth)
    encoder.setFragmentTexture(texture, index: 0)
    encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
    encoder.setDepthStencilState(overlayDepth)
    if let scene, let routeBuffer, !scene.routes.isEmpty {
      encoder.setRenderPipelineState(pipeline.routes)
      encoder.setVertexBuffer(routeBuffer, offset: 0, index: 1)
      func draw(_ range: Range<Int>) {
        let count = arcSegments == 32 ? min(2000, range.count) : range.count
        if count > 0 {
          encoder.drawPrimitives(
            type: .triangleStrip, vertexStart: 0,
            vertexCount: 2 * (arcSegments + 1), instanceCount: count,
            baseInstance: range.upperBound - count)
        }
      }
      if blend < 1 { draw(0..<scene.globeRouteCount) }
      if blend > 0 { draw(scene.globeRouteCount..<scene.routes.count) }
    }
    if let scene, let pointBuffer, !scene.nodes.isEmpty {
      encoder.setRenderPipelineState(pipeline.points)
      encoder.setVertexBuffer(pointBuffer, offset: 0, index: 1)
      encoder.drawPrimitives(type: .point, vertexStart: 0, vertexCount: scene.nodes.count)
    }
    encoder.endEncoding()
    guard post.finish(command, target: target) else { return false }
    if let scene, blend == 0 || blend == 1 {
      let limit = blend == 1 ? 20 : (arcSegments >= 64 ? 12 : (arcSegments >= 48 ? 8 : 4))
      labelRenderer?.draw(
        command: command, target: target, scene: scene, camera: camera,
        stars: blend == 1, scale: CGFloat(scale), limit: limit, selected: key?.selection,
        hovered: hovered, enabled: drawLabels)
    }
    return true
  }

  #if DEBUG
    func renderSnapshot(blend: Float, time: Float) throws -> CGImage {
      labelRenderer?.resetPlacement()
      let width = 1600
      let height = 1000
      let row = width * 4
      let desc = MTLTextureDescriptor.texture2DDescriptor(
        pixelFormat: .bgra8Unorm_srgb, width: width, height: height, mipmapped: false)
      desc.storageMode = .private
      desc.usage = [.renderTarget]
      guard let device, let target = device.makeTexture(descriptor: desc),
        let command = commandQueue?.makeCommandBuffer()
      else { throw SnapshotError.allocation }
      let options: MTLResourceOptions =
        device.hasUnifiedMemory ? .storageModeShared : .storageModeManaged
      guard let buffer = device.makeBuffer(length: row * height, options: options) else {
        throw SnapshotError.allocation
      }
      let pass = MTLRenderPassDescriptor()
      pass.colorAttachments[0].texture = target
      pass.colorAttachments[0].loadAction = .clear
      pass.colorAttachments[0].storeAction = .store
      guard
        encode(
          command: command, pass: pass, size: CGSize(width: width, height: height), scale: 1,
          blend: blend, time: time),
        let blit = command.makeBlitCommandEncoder()
      else { throw SnapshotError.encoding }
      blit.copy(
        from: target, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
        sourceSize: MTLSize(width: width, height: height, depth: 1), to: buffer,
        destinationOffset: 0,
        destinationBytesPerRow: row, destinationBytesPerImage: row * height)
      if buffer.storageMode == .managed { blit.synchronize(resource: buffer) }
      blit.endEncoding()
      command.commit()
      command.waitUntilCompleted()
      if let error = command.error { throw error }
      let data = Data(bytes: buffer.contents(), count: row * height)
      let bitmap = CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedFirst.rawValue).union(
        .byteOrder32Little)
      guard let provider = CGDataProvider(data: data as CFData),
        let space = CGColorSpace(name: CGColorSpace.sRGB),
        let image = CGImage(
          width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: row,
          space: space, bitmapInfo: bitmap, provider: provider, decode: nil,
          shouldInterpolate: false, intent: .defaultIntent)
      else { throw SnapshotError.encoding }
      return image
    }
    private enum SnapshotError: Error { case allocation, encoding }
  #endif

  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    if let tracked { removeTrackingArea(tracked) }
    let area = NSTrackingArea(
      rect: bounds,
      options: [
        .mouseMoved, .mouseEnteredAndExited,
        .activeInKeyWindow, .inVisibleRect,
      ], owner: self, userInfo: nil)
    addTrackingArea(area)
    tracked = area
  }

  private func hit(_ point: CGPoint) -> PickTarget? {
    let pick = AppSignposts.render.beginInterval("pick", id: AppSignposts.render.makeSignpostID())
    defer { AppSignposts.render.endInterval("pick", pick) }
    guard stars ? blend == 1 : blend == 0 else { return nil }
    guard let scene else { return nil }
    var best: PickTarget?
    var distance: CGFloat = 13
    for t in scene.targets where t.star == stars {
      guard let s = camera.project(t.position, rect: bounds, star: stars) else { continue }
      let d = hypot(s.x - point.x, s.y - point.y)
      if d < distance {
        best = t
        distance = d
      }
    }
    if best != nil || stars { return best }
    distance = 8
    // Endpoint discs take precedence; then test the screen-space distance to each polyline.
    for arc in scene.arcs {
      let a = simd_normalize(arc.start)
      let b = simd_normalize(arc.end)
      let dot = max(-1, min(1, simd_dot(a, b)))
      let angle = acos(dot)
      var perp = b - dot * a
      if simd_length_squared(perp) < 1e-9 {
        perp = simd_cross(abs(a.y) < 0.9 ? SIMD3(0, 1, 0) : SIMD3(1, 0, 0), a)
      }
      perp = simd_normalize(perp)
      var last: CGPoint?
      for i in 0...20 {
        let t = Float(i) / 20
        let v = cos(t * angle) * a + sin(t * angle) * perp
        let h =
          (1 - t) * simd_length(arc.start) + t * simd_length(arc.end) + (0.035 + 0.19 * angle / .pi)
          * sin(t * .pi)
        let p = camera.project(v * h, rect: bounds)
        if let a = last, let b = p {
          let dx = b.x - a.x
          let dy = b.y - a.y
          let u = max(
            0,
            min(1, ((point.x - a.x) * dx + (point.y - a.y) * dy) / max(0.0001, dx * dx + dy * dy)))
          let d = hypot(point.x - a.x - u * dx, point.y - a.y - u * dy)
          if d < distance {
            distance = d
            best = PickTarget(
              position: v * h, selection: arc.selection, label: arc.label, star: false)
          }
        }
        last = p
      }
    }
    return best
  }

  override func mouseMoved(with event: NSEvent) {
    let target = hit(convert(event.locationInWindow, from: nil))
    hovered = target?.selection
    onHover?(target?.label ?? "")
  }
  override func mouseExited(with event: NSEvent) {
    hovered = nil
    onHover?("")
  }
  override func mouseDown(with event: NSEvent) {
    window?.makeFirstResponder(self)
    startPoint = event.locationInWindow
    lastInput = ProcessInfo.processInfo.systemUptime
    velocity = .zero
    focusTarget = nil
    starTarget = nil
    dragged = false
  }
  override func mouseDragged(with event: NSEvent) {
    if hypot(event.locationInWindow.x - startPoint.x, event.locationInWindow.y - startPoint.y) < 3
      && !dragged
    {
      return
    }
    dragged = true
    if stars {
      let scale = Float(2 * OrbitCamera.tangent * camera.starRadius) / Float(max(1, bounds.height))
      camera.starPan += SIMD2(-Float(event.deltaX), Float(event.deltaY)) * scale
      lastInput = ProcessInfo.processInfo.systemUptime
      return
    }
    let delta =
      SIMD2(Float(-event.deltaX), Float(event.deltaY)) * Float(3.0 / max(1, bounds.height))
    camera.longitude += delta.x
    camera.latitude = max(-1.52, min(1.52, camera.latitude + delta.y))
    velocity = delta * 28
    lastInput = ProcessInfo.processInfo.systemUptime
  }
  override func mouseUp(with event: NSEvent) {
    defer { dragged = false }
    guard !dragged else { return }
    let target = hit(convert(event.locationInWindow, from: nil))
    onPick?(target?.selection)
    if event.clickCount == 2, stars, let target {
      let point = SIMD2(target.position.x, target.position.y)
      if reduced || animationStopped { camera.starPan = point } else { starTarget = point }
      return
    }
    if event.clickCount == 2, let location = target?.coordinate {
      let target = SIMD2(location.longitude, location.latitude) * (.pi / 180)
      if reduced || animationStopped {
        camera.longitude = target.x
        camera.latitude = target.y
      } else {
        focusTarget = target
      }
    }
  }
  override func scrollWheel(with event: NSEvent) {
    lastInput = ProcessInfo.processInfo.systemUptime
    zoom(exp(Float(event.scrollingDeltaY) * 0.009))
  }
  override func magnify(with event: NSEvent) {
    lastInput = ProcessInfo.processInfo.systemUptime
    zoom(exp(-Float(event.magnification)))
  }
  private func zoom(_ change: Float) {
    if stars {
      camera.starRadius = max(1.25, min(10, camera.starRadius * change))
    } else {
      camera.radius = max(1.7, min(7, camera.radius * change))
    }
  }
  override func keyDown(with event: NSEvent) {
    lastInput = ProcessInfo.processInfo.systemUptime
    switch event.keyCode {
    case 123: camera.longitude -= 0.1
    case 124: camera.longitude += 0.1
    case 125: camera.latitude = max(-1.52, camera.latitude - 0.1)
    case 126: camera.latitude = min(1.52, camera.latitude + 0.1)
    default:
      switch event.charactersIgnoringModifiers {
      case "=", "+": zoom(0.9)
      case "-": zoom(1.1)
      default: super.keyDown(with: event)
      }
    }
  }
}
