import MetalKit
import SwiftUI
import simd

// Metal publishes a fully initialized resource at completion. The older supported SDKs
// lack Sendable annotations. Its sole consumer is the renderer on the main actor.
private struct PreparedMetal<Resource>: @unchecked Sendable {
  let value: Resource
}

@MainActor func prepareMetal<Resource>(
  _ start: (@escaping @Sendable (Resource?, Error?) -> Void) -> Void
) async throws -> Resource {
  let prepared: PreparedMetal<Resource> = try await withCheckedThrowingContinuation {
    continuation in
    start { resource, error in
      if let resource {
        continuation.resume(returning: PreparedMetal(value: resource))
      } else {
        continuation.resume(throwing: error ?? CocoaError(.coderInvalidValue))
      }
    }
  }
  return prepared.value
}

private struct Uniforms {
  var rotation, lens, screen, options, starView: SIMD4<Float>
}

// QuartzCore in the macOS 15 SDK has no Sendable annotations for CAMetalLayer.
// Only the pool acquisition runs off the main actor. Transfer each result exactly once.
private struct DrawableSource: @unchecked Sendable {
  let layer: CAMetalLayer

  func request(
    on queue: DispatchQueue,
    deliver: @escaping @MainActor @Sendable (sending CAMetalDrawable?) -> Void
  ) {
    queue.async {
      let event = AppSignposts.render.beginInterval(
        "nextDrawable", id: AppSignposts.render.makeSignpostID())
      let drawable = autoreleasepool { layer.nextDrawable() }
      AppSignposts.render.endInterval("nextDrawable", event)
      let delivery = AppSignposts.render.beginInterval(
        "drawableHandoff", id: AppSignposts.render.makeSignpostID())
      DispatchQueue.main.async {
        AppSignposts.render.endInterval("drawableHandoff", delivery)
        deliver(drawable)
      }
    }
  }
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
    let creation = LaunchStage.begin("metal_device")
    let device = MTLCreateSystemDefaultDevice()
    LaunchStage.end(creation)
    let surface = GlobeSurface(frame: .zero, device: device)
    surface.onPick = { model.select($0) }
    surface.onHover = { hover = $0 }
    surface.onFirstDisplay = { model.begin() }
    surface.onFailure = { message in
      renderError = message
      model.begin()
    }
    return surface
  }

  func updateNSView(_ surface: GlobeSurface, context: Context) {
    surface.probe = model.presentation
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
    case draw(UInt64, UInt64, Float, Double, acquisition: Double)
    case gpu(UInt64, Double)
    case presented(UInt64, Double)
  }
  // The performance XCTest attaches this observer only for its own visible window.
  var timingObserver: (@MainActor @Sendable (TimingEvent) -> Void)?
  struct RenderWorkload: Codable, Equatable {
    let sceneSamples, bloomLayers, configuredArcSegments: Int
    let labelsEnabled: Bool
    let installedGlobeRoutes, installedStarLinks: Int
  }

  struct DrawDetail: Codable {
    let tier: RenderTier
    let fps, globeRoutes, starLinks: Int
  }
  final class BenchmarkState {
    let lowPower: Bool
    let onWindow: (AdaptiveRenderQuality.Window) -> Void
    var globeRoutes = 0
    var starLinks = 0

    init(lowPower: Bool, onWindow: @escaping (AdaptiveRenderQuality.Window) -> Void) {
      self.lowPower = lowPower
      self.onWindow = onWindow
    }
  }
  // Only the explicit synthetic benchmark installs a recorder.
  var benchmark: BenchmarkState?
  var benchmarkDetail: DrawDetail? {
    guard let benchmark else { return nil }
    return
      DrawDetail(
        tier: qualityControl.tier, fps: preferredFramesPerSecond,
        globeRoutes: benchmark.globeRoutes,
        starLinks: benchmark.starLinks)
  }

  // The benchmark reads this synchronously on the draw event, after encode and
  // before the main actor can install a newer scene or resize the attachments.
  var benchmarkWorkload: RenderWorkload? {
    guard let allocation = post?.benchmarkAllocation, let scene, routeBuffer != nil else {
      return nil
    }
    return RenderWorkload(
      sceneSamples: allocation.samples, bloomLayers: allocation.bloomLayers,
      configuredArcSegments: arcSegments, labelsEnabled: drawLabels && labelRenderer != nil,
      installedGlobeRoutes: scene.globeRouteCount,
      installedStarLinks: scene.routes.count - scene.globeRouteCount)
  }
  private var measuredDraw: UInt64 = 0
  private let drawableQueue = DispatchQueue(
    label: "io.github.flamingoff.netglobe.drawable", qos: .userInteractive)
  private var acquiringDrawable = false
  private var drawableEpoch: UInt64 = 0
  private var requestMainSeconds = 0.0

  override var isPaused: Bool {
    didSet {
      if isPaused {
        drawableEpoch &+= 1
        if !oldValue { qualityControl.resetSamples() }
      }
    }
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    drawableEpoch &+= 1
  }
  private struct SceneOptions: Equatable, Sendable {
    let selection: Selection?
    let hidden: Set<UInt32>
    let focus: UInt32?
    let search: String
    let alternate: Bool
    let home: Coordinate?
  }
  private struct SceneKey: Equatable, Sendable {
    let session: Int
    let seq: UInt64
    let options: SceneOptions
  }
  private struct SceneRequest: Sendable {
    let key: SceneKey
    let frame: TrafficFrame
    let probeFrame: PresentationProbe.Frame?

    func build() -> SceneGeometry {
      let event = AppSignposts.render.beginInterval(
        "geometry", id: AppSignposts.render.makeSignpostID())
      defer { AppSignposts.render.endInterval("geometry", event) }
      let options = key.options
      return SceneGeometry(
        frame: frame, hidden: options.hidden, focused: options.focus, selection: options.selection,
        alternate: options.alternate, search: options.search, homeOverride: options.home)
    }
  }
  // One running producer and one replaceable request. Rendering reads only the installed scene.
  private var pending: SceneRequest?
  private var preparing = false
  private var requestEpoch: UInt64 = 0
  private var hasDrawnScene = false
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
  private var qualityControl = AdaptiveRenderQuality()
  private var wantsBloom = true
  private var highContrast = false
  private var scene: SceneGeometry? {
    didSet { labelRenderer?.invalidateLayout() }
  }
  private var commandQueue: MTLCommandQueue?
  private struct Pipelines {
    let globe, cachedSky, routes, links, points: MTLRenderPipelineState
  }
  private var pipelines: [Int: Pipelines] = [:]
  private struct ReverseRoutes {
    let seed, under, links, background, uncachedBackground, points: MTLRenderPipelineState
    let stencil: MTLDepthStencilState
  }
  private var reverseRoutes: ReverseRoutes?
  private var routeCoverage: MTLTexture?
  private static let reverseBaseLayers: UInt32 = 6
  private static let estimatedTailBaseLayers: UInt32 = 5
  private struct TailPass {
    let pipeline: MTLRenderPipelineState
    let stencil: MTLDepthStencilState
  }
  private var tailPass: TailPass?
  private var skyCache: SkyCache?
  private var post: GlobePostProcessing?
  private var labelRenderer: GlobeLabels?
  private var drawLabels = true
  private var hovered: Selection?
  private var globeDepth: MTLDepthStencilState?
  private var overlayDepth: MTLDepthStencilState?
  private var texture: MTLTexture?
  private struct ProjectionKey: Equatable {
    let rotation: SIMD4<Float>
    let lens: SIMD2<Float>
    let pixels: SIMD2<Float>
    let segments: Int
  }
  private var projectionKey: ProjectionKey? {
    didSet { if projectionKey == nil { stripMapKey = nil } }
  }
  private var projectArcs: MTLComputePipelineState?
  private var curveBuffer, projectedBuffer: MTLBuffer?
  private struct MaterialPipelines {
    let shade: MTLComputePipelineState
    let forward, reverse: MTLRenderPipelineState
  }
  private var materialPipelines: MaterialPipelines?
  private var materialBuffers: (strokes: MTLBuffer, rows: MTLBuffer)?
  private var materialUploadPending = false
  private var materialTable: MTLTexture?
  private var routeBuffer: MTLBuffer?
  private var pointBuffer: MTLBuffer?
  private(set) var failure: String? {
    didSet { if let failure { onFailure?(failure) } }
  }
  var onFailure: ((String) -> Void)?
  var onFirstDisplay: (() -> Void)?
  private var preparation: Task<Void, Never>?
  private var emptyGlobe: MTLRenderPipelineState?
  private var submittedFirstGlobe = false
  private var rendererReady = false

  func waitForRenderer() async {
    await preparation?.value
  }
  var onPick: ((Selection?) -> Void)?
  var onHover: ((String) -> Void)?
  weak var probe: PresentationProbe?
  private var displayedProbeFrame: PresentationProbe.Frame?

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
    preparation = Task { [weak self] in await self?.prepareRenderer(device) }
  }

  private func prepareRenderer(_ device: MTLDevice?) async {
    guard let device, let library = device.makeDefaultLibrary(),
      let map = Bundle.main.url(forResource: "earth-mask", withExtension: "png")
    else {
      failure = String(localized: "Metal or map resources are unavailable.")
      return
    }
    do {
      commandQueue = device.makeCommandQueue()
      let mask = LaunchStage.begin("earth_mask_png")
      texture = try await prepareMetal { completion in
        MTKTextureLoader(device: device).newTexture(
          URL: map,
          options: [
            .SRGB: false, .origin: MTKTextureLoader.Origin.topLeft.rawValue,
          ], completionHandler: completion)
      }
      LaunchStage.end(mask)
      let first = MTLRenderPipelineDescriptor()
      first.vertexFunction = library.makeFunction(name: "skyVertex")
      first.fragmentFunction = library.makeFunction(name: "shadeReverseBackground")
      first.colorAttachments[0].pixelFormat = colorPixelFormat
      let bootstrap = LaunchStage.begin("empty_globe_pipeline")
      emptyGlobe = try await prepareMetal { done in
        device.makeRenderPipelineState(descriptor: first, completionHandler: done)
      }
      LaunchStage.end(bootstrap)
      let compilation = LaunchStage.begin("metal_pipelines")
      defer { LaunchStage.end(compilation) }
      func pipeline(
        _ vertex: String, _ fragment: String, samples: Int, blend: Bool,
        stencil: Bool = false, under: Bool = false
      ) async throws
        -> MTLRenderPipelineState
      {
        let p = MTLRenderPipelineDescriptor()
        p.vertexFunction = library.makeFunction(name: vertex)
        p.fragmentFunction = library.makeFunction(name: fragment)
        p.depthAttachmentPixelFormat = .depth32Float
        if stencil { p.stencilAttachmentPixelFormat = .stencil8 }
        p.rasterSampleCount = samples
        let attachment = p.colorAttachments[0]!
        attachment.pixelFormat = .rgba16Float
        attachment.isBlendingEnabled = blend
        attachment.sourceRGBBlendFactor = .one
        attachment.destinationRGBBlendFactor = .oneMinusSourceAlpha
        attachment.sourceAlphaBlendFactor = .one
        attachment.destinationAlphaBlendFactor = .oneMinusSourceAlpha
        if under {
          attachment.sourceRGBBlendFactor = .oneMinusDestinationAlpha
          attachment.destinationRGBBlendFactor = .one
          attachment.sourceAlphaBlendFactor = .oneMinusDestinationAlpha
          attachment.destinationAlphaBlendFactor = .one
        }
        return try await prepareMetal { done in
          device.makeRenderPipelineState(descriptor: p, completionHandler: done)
        }
      }
      // The reverse pipelines use separate depth32Float and stencil8 attachments.
      let supportsRouteStencil =
        device.supportsFamily(.apple7) && device.supportsTextureSampleCount(4)
      if supportsRouteStencil,
        let shader = library.makeFunction(name: "shadeGlobeMaterials"),
        let shade = try? await prepareMetal({ done in
          device.makeComputePipelineState(function: shader, completionHandler: done)
        }),
        let forward = try? await pipeline(
          "globeMaterialVertex", "globeMaterialColor", samples: 4, blend: true),
        let reverse = try? await pipeline(
          "reverseGlobeMaterialVertex", "globeMaterialColor", samples: 4, blend: true,
          stencil: true, under: true)
      {
        materialPipelines = MaterialPipelines(shade: shade, forward: forward, reverse: reverse)
      }
      for count in [1, 4] where device.supportsTextureSampleCount(count) {
        pipelines[count] = try await Pipelines(
          globe: pipeline("skyVertex", "skyFragment", samples: count, blend: false),
          cachedSky: pipeline("skyVertex", "loadSky", samples: count, blend: false),
          routes: pipeline("routeVertex", "routeFragment", samples: count, blend: true),
          links: pipeline("starLinkVertex", "routeFragment", samples: count, blend: true),
          points: pipeline("nodeVertex", "nodeFragment", samples: count, blend: true))
      }
      stripPipelines = await StripPipelines(device: device, library: library)
      guard let projection = library.makeFunction(name: "projectGlobeArcs") else {
        failure = String(localized: "Metal or map resources are unavailable.")
        return
      }
      projectArcs = try await prepareMetal { done in
        device.makeComputePipelineState(function: projection, completionHandler: done)
      }
      skyCache = try await SkyCache(device: device, library: library)
      post = try await GlobePostProcessing(device: device, library: library)
      labelRenderer = try await GlobeLabels(device: device, library: library)
      let depth = MTLDepthStencilDescriptor()
      depth.depthCompareFunction = .always
      depth.isDepthWriteEnabled = true
      globeDepth = device.makeDepthStencilState(descriptor: depth)
      depth.depthCompareFunction = .lessEqual
      depth.isDepthWriteEnabled = false
      overlayDepth = device.makeDepthStencilState(descriptor: depth)
      // Keep the ordinary depth, sample count and pipelines for every ineligible scene.
      if supportsRouteStencil {
        let face = MTLStencilDescriptor()
        face.stencilCompareFunction = .greater  // reference > stored coverage count
        face.depthStencilPassOperation = .incrementClamp
        let counted = MTLDepthStencilDescriptor()
        counted.depthCompareFunction = .lessEqual
        counted.frontFaceStencil = face
        counted.backFaceStencil = face
        if let stencil = device.makeDepthStencilState(descriptor: counted),
          let seed = try? await pipeline(
            "skyVertex", "clearColorLoadGlobeDepth", samples: 4, blend: false, stencil: true),
          let routes = try? await pipeline(
            "reverseRouteVertex", "routeFragment", samples: 4, blend: true, stencil: true,
            under: true),
          let links = try? await pipeline(
            "reverseStarLinkVertex", "routeFragment", samples: 4, blend: true, stencil: true,
            under: true),
          let background = try? await pipeline(
            "skyVertex", "readGlobeBackground", samples: 4, blend: true, stencil: true, under: true),
          let uncached = try? await pipeline(
            "skyVertex", "shadeReverseBackground", samples: 4, blend: true, stencil: true,
            under: true),
          let points = try? await pipeline(
            "nodeVertex", "nodeFragment", samples: 4, blend: true, stencil: true)
        {
          reverseRoutes = ReverseRoutes(
            seed: seed, under: routes, links: links, background: background,
            uncachedBackground: uncached, points: points, stencil: stencil)
          // Select only samples whose route count actually reached the cap. Keep that count intact.
          let full = MTLStencilDescriptor()
          full.stencilCompareFunction = .equal
          full.writeMask = 0
          let matching = MTLDepthStencilDescriptor()
          matching.frontFaceStencil = full
          matching.backFaceStencil = full
          if let stencil = device.makeDepthStencilState(descriptor: matching),
            let tail = try? await pipeline(
              "skyVertex", "globeTailColor", samples: 4, blend: true, stencil: true, under: true)
          {
            tailPass = TailPass(pipeline: tail, stencil: stencil)
          }
        }
      }
      rendererReady = true
      if let scene, !scene.globeMaterials.isEmpty { materialUploadPending = true }
    } catch { failure = error.localizedDescription }
  }

  override var acceptsFirstResponder: Bool { true }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    drawableEpoch &+= 1
    let center = NotificationCenter.default
    center.removeObserver(self, name: NSWindow.didChangeOcclusionStateNotification, object: nil)
    if let window {
      if !AppSignposts.observedWindow {
        AppSignposts.observedWindow = true
        LaunchStage.point("first_window_attached")
      }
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
    if visible && !AppSignposts.observedVisibleWindow {
      AppSignposts.observedVisibleWindow = true
      LaunchStage.point("first_window_visible")
    }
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
    wantsBloom = bloom
    let process = ProcessInfo.processInfo
    let lowPower = process.isLowPowerModeEnabled || benchmark?.lowPower == true
    qualityControl.configure(
      preference: quality, appleGPU: device?.supportsFamily(.apple7) == true,
      displayHz: window?.screen?.maximumFramesPerSecond ?? 60,
      lowPower: lowPower, serious: process.thermalState == .serious,
      critical: process.thermalState == .critical, animating: !paused && !reduced)
    applyQuality()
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
    let options = SceneOptions(
      selection: selection, hidden: hidden, focus: focused,
      search: search, alternate: alternate, home: home)
    let next = SceneKey(session: probe?.session ?? 0, seq: frame.sequence, options: options)
    let latest = pending?.key ?? key
    guard next != latest else {
      // A mode or quality change can reuse the last installed traffic tick.
      if !stars, samples == 4, let scene { uploadMaterialsIfNeeded(scene) }
      return
    }
    let request = SceneRequest(key: next, frame: frame, probeFrame: probe?.frame(frame))
    if hasDrawnScene, window != nil, !isPaused, let latest,
      next.session == latest.session, next.options == latest.options, next.seq > latest.seq
    {
      pending = request
      if !preparing { startPreparing(request) }
    } else {
      // First frames, source changes, interactive edits and offscreen rendering are synchronous.
      requestEpoch &+= 1
      pending = nil
      if next.session != key?.session || next.seq == 0 { hasDrawnScene = false }
      install(request, geometry: request.build())
    }
  }

  private func startPreparing(_ request: SceneRequest) {
    preparing = true
    let epoch = requestEpoch
    let text = stars && blend == 1 && drawLabels ? labelRenderer?.preparation(camera: camera) : nil
    Task.detached(priority: .userInitiated) { [weak self] in
      let geometry = request.build()
      let labels = text?.rasterize(geometry)
      await self?.finishedPreparing(request, epoch: epoch, geometry: geometry, labels: labels)
    }
  }

  private func finishedPreparing(
    _ request: SceneRequest, epoch: UInt64, geometry: SceneGeometry, labels: GlobeLabels.Prepared?
  ) {
    preparing = false
    guard let latest = pending else { return }
    if epoch == requestEpoch, request.key == latest.key {
      pending = nil
      install(request, geometry: geometry, labels: labels)
      return
    }
    // Under sustained producer load, show completed ticks from the current filter and session
    // before starting the newest one. Never reinstall a tick older than the displayed scene.
    if epoch == requestEpoch, request.key.session == latest.key.session,
      request.key.options == latest.key.options,
      request.key.seq > (key?.seq ?? 0), request.key.seq < latest.key.seq
    {
      install(request, geometry: geometry, labels: labels)
    }
    startPreparing(latest)
  }

  private func upload<T>(_ array: [T]) -> MTLBuffer? {
    array.withUnsafeBytes { bytes in
      guard let device, let pointer = bytes.baseAddress, !bytes.isEmpty else { return nil }
      let options: MTLResourceOptions =
        device.hasUnifiedMemory ? .storageModeShared : .storageModeManaged
      let buffer = device.makeBuffer(bytes: pointer, length: bytes.count, options: options)
      if buffer?.storageMode == .managed { buffer?.didModifyRange(0..<bytes.count) }
      return buffer
    }
  }

  // Keep allocation outside draw. A failed optional upload uses the regular renderer for this
  // scene; the next installation can try again. A star-only tick needs neither globe buffer.
  private func uploadMaterialsIfNeeded(_ geometry: SceneGeometry) {
    guard materialUploadPending else { return }
    materialUploadPending = false
    if let rows = upload(geometry.globeMaterials), let strokes = upload(geometry.materialStrokes) {
      materialBuffers = (strokes, rows)
    }
  }

  @discardableResult
  private func install(
    _ request: SceneRequest, geometry: SceneGeometry, labels: GlobeLabels.Prepared? = nil
  ) -> Bool {
    let uploadInterval = AppSignposts.render.beginInterval(
      "upload", id: AppSignposts.render.makeSignpostID())
    defer { AppSignposts.render.endInterval("upload", uploadInterval) }
    let curvesChanged = scene?.globeCurves != geometry.globeCurves || curveBuffer == nil
    let nextCurves = curvesChanged ? upload(geometry.globeCurves) : curveBuffer
    let nextRoutes = upload(geometry.routes)
    let nextPoints = upload(geometry.nodes)
    guard geometry.globeCurves.isEmpty || nextCurves != nil,
      geometry.routes.isEmpty || nextRoutes != nil, geometry.nodes.isEmpty || nextPoints != nil
    else { return false }
    if curvesChanged { projectionKey = nil }
    let home = request.key.options.home ?? request.frame.home
    stripHome = SIMD2(home.longitude * .pi / 180, home.latitude * .pi / 180)
    stripOrder = nil
    curveBuffer = nextCurves
    materialBuffers = nil
    materialUploadPending = materialPipelines != nil && !geometry.globeMaterials.isEmpty
    if !stars, samples == 4 { uploadMaterialsIfNeeded(geometry) }
    routeBuffer = nextRoutes
    pointBuffer = nextPoints
    scene = geometry
    labelRenderer?.install(labels)
    key = request.key
    displayedProbeFrame = request.probeFrame
    return true
  }

  override func draw(_ dirtyRect: NSRect) {
    let started = timingObserver == nil ? 0 : CACurrentMediaTime()
    guard !isPaused, let window, let layer = layer as? CAMetalLayer else { return }
    guard !acquiringDrawable else {
      AppSignposts.render.emitEvent("drawableBusy")
      if started != 0 { requestMainSeconds += CACurrentMediaTime() - started }
      return
    }
    let epoch = drawableEpoch
    let pixels = drawableSize
    let scale = window.backingScaleFactor
    guard pixels.width >= 1, pixels.height >= 1 else { return }
    acquiringDrawable = true
    DrawableSource(layer: layer).request(on: drawableQueue) { [weak self, weak window] drawable in
      guard let self else { return }
      let resumed = timingObserver == nil ? 0 : CACurrentMediaTime()
      acquiringDrawable = false
      guard let drawable, let window, self.window === window, !isPaused, drawableEpoch == epoch,
        !isHiddenOrHasHiddenAncestor, window.occlusionState.contains(.visible),
        drawable.layer === self.layer, drawableSize == pixels, window.backingScaleFactor == scale,
        drawable.texture.width == Int(pixels.width.rounded()),
        drawable.texture.height == Int(pixels.height.rounded())
      else {
        AppSignposts.render.emitEvent("drawableDiscarded")
        return
      }
      // Charge the main-thread enqueue/checks and encoding, excluding the worker's wait.
      render(
        drawable, started: resumed == 0 ? 0 : resumed - requestMainSeconds,
        acquisition: started > 0 && resumed > 0 ? resumed - started : 0)
    }
    requestMainSeconds = started == 0 ? 0 : CACurrentMediaTime() - started
  }

  private func render(_ drawable: CAMetalDrawable, started: Double, acquisition: Double) {
    let observer = timingObserver
    guard let command = commandQueue?.makeCommandBuffer() else { return }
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
    let showingEmptyGlobe = !rendererReady || !submittedFirstGlobe
    if showingEmptyGlobe {
      guard let emptyGlobe, let texture else { return }
      let pass = MTLRenderPassDescriptor()
      pass.colorAttachments[0].texture = drawable.texture
      pass.colorAttachments[0].loadAction = .dontCare
      pass.colorAttachments[0].storeAction = .store
      guard let encoder = command.makeRenderCommandEncoder(descriptor: pass) else { return }
      var uniforms = globeUniforms(
        size: drawableSize, scale: Float(window?.backingScaleFactor ?? 1),
        blend: 0, time: clock)
      encoder.setRenderPipelineState(emptyGlobe)
      encoder.setFragmentBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 0)
      encoder.setFragmentTexture(texture, index: 0)
      encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
      encoder.endEncoding()
      submittedFirstGlobe = true
    } else {
      guard
        encode(
          command: command, target: drawable.texture, size: drawableSize,
          scale: Float(window?.backingScaleFactor ?? 1), blend: blend, time: clock)
      else { return }
    }
    let frameForProbe =
      showingEmptyGlobe
      ? nil
      : displayedProbeFrame.flatMap {
        probe?.needsDisplayTime($0) == true ? $0 : nil
      }
    let hasTrafficSequence = !showingEmptyGlobe && (key?.seq ?? 0) > 0
    if onFirstDisplay != nil || !AppSignposts.sawGlobe || frameForProbe != nil
      || (hasTrafficSequence && !AppSignposts.sawTraffic)
    {
      let currentProbe = probe
      drawable.addPresentedHandler { @Sendable [weak self] presented in
        let timestamp = presented.presentedTime
        guard timestamp > 0 else { return }
        Task { @MainActor [weak self] in
          let firstDisplay = self?.onFirstDisplay
          self?.onFirstDisplay = nil
          AppSignposts.firstGlobe(at: timestamp)
          if hasTrafficSequence { AppSignposts.firstTraffic(at: timestamp) }
          AppSignposts.didPresent(at: timestamp)
          firstDisplay?()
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
        guard command.status == .completed else { return }
        let time = command.gpuEndTime - command.gpuStartTime
        Task { @MainActor in observer(.gpu(id, time)) }
      }
    }
    if qualityControl.monitors {
      let epoch = qualityControl.epoch
      command.addCompletedHandler { @Sendable [weak self] command in
        guard command.status == .completed else { return }
        let end = command.gpuEndTime
        let duration = end - command.gpuStartTime
        Task { @MainActor in
          guard let self, self.qualityControl.epoch == epoch else { return }
          self.qualityControl.recordGPU(ended: end, duration: duration)
        }
      }
      drawable.addPresentedHandler { @Sendable [weak self] drawable in
        let time = drawable.presentedTime
        Task { @MainActor in
          guard let self, self.qualityControl.epoch == epoch,
            let window = self.qualityControl.presented(at: time)
          else { return }
          if window.before != window.after { self.applyQuality() }
          self.benchmark?.onWindow(window)
        }
      }
    }
    command.present(drawable)
    command.commit()
    if hasTrafficSequence { hasDrawnScene = true }
    if let observer {
      observer(
        .draw(
          measuredDraw, key?.seq ?? 0, blend, CACurrentMediaTime() - started,
          acquisition: acquisition))
    }
  }

  private func applyQuality() {
    let tier = qualityControl.tier
    arcSegments = tier.segments
    samples = tier.samples == 4 && pipelines[4] != nil ? 4 : 1
    bloomLevels = highContrast || !wantsBloom ? 0 : tier.bloom
    let fps = animationStopped || reduced ? 20 : tier.fps
    if preferredFramesPerSecond != fps { preferredFramesPerSecond = fps }
  }

  // All apps flying to the same place use the same centerline and screen normal.
  // Retain that projection until the camera, tessellation, viewport or curves change.
  private func project(_ uniforms: inout Uniforms, command: MTLCommandBuffer) -> Bool {
    guard let device, let projectArcs, let curveBuffer, let scene else { return false }
    let key = ProjectionKey(
      rotation: uniforms.rotation, lens: SIMD2(uniforms.lens.x, uniforms.lens.y),
      pixels: SIMD2(uniforms.screen.x, uniforms.screen.y), segments: arcSegments)
    if projectionKey == key { return true }
    var count = UInt32(scene.globeCurves.count * (arcSegments + 1))
    // Metal aligns float4 + float2 to two float4 slots.
    let size = Int(count) * 2 * MemoryLayout<SIMD4<Float>>.stride
    if (projectedBuffer?.length ?? 0) < size {
      projectedBuffer = device.makeBuffer(length: size, options: .storageModePrivate)
    }
    guard let projectedBuffer, let kernel = command.makeComputeCommandEncoder() else {
      return false
    }
    kernel.setComputePipelineState(projectArcs)
    kernel.setBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 0)
    kernel.setBuffer(curveBuffer, offset: 0, index: 1)
    kernel.setBuffer(projectedBuffer, offset: 0, index: 2)
    kernel.setBytes(&count, length: MemoryLayout<UInt32>.stride, index: 3)
    let width = projectArcs.threadExecutionWidth
    kernel.dispatchThreadgroups(
      MTLSize(width: (Int(count) + width - 1) / width, height: 1, depth: 1),
      threadsPerThreadgroup: MTLSize(width: width, height: 1, depth: 1))
    kernel.endEncoding()
    projectionKey = key
    return true
  }

  // Scale the layer count with opacity, preserving the residual transmittance of this
  // profile's endpoint. The optional globe-tail colour itself is an empirical estimate.
  // Return 0 when the opacity is too small to get useful culling within 32 layers.
  private static func routeLayerLimit(
    _ blend: Float, reduced: Bool, scene: SceneGeometry,
    globe: Bool, links: Bool, baseLayers: UInt32
  ) -> UInt32 {
    func smooth(_ t: Float) -> Float {
      let x = min(1, max(0, t))
      return x * x * (3 - 2 * x)
    }
    // Metal rounds 0.66 to this exact binary16 value. A half ULP bound on each
    // conversion keeps the limit conservative on hosts without Swift Float16.
    let opaqueFloor = 0.66015625
    let roundingBound = 1.0 / 2048.0
    func alpha(_ fade: Float, style: Float) -> Double {
      let safe = (blend == 0 || blend == 1) ? fade : max(0, fade - 0.00001)
      let opacity = Double(safe * style)
      if opacity == 1 { return opaqueFloor }
      return max(0, (opacity - roundingBound) * opaqueFloor - roundingBound)
    }
    var floor = 1.0
    if globe {
      floor = min(
        floor, alpha(reduced ? 1 - blend : 1 - smooth(2 * blend), style: scene.globeAlphaFloor))
    }
    if links {
      floor = min(
        floor, alpha(reduced ? blend : smooth(2 * blend - 1), style: scene.linkAlphaFloor))
    }
    guard floor > 0 else { return 0 }
    if floor >= opaqueFloor { return baseLayers }
    let target = Double(baseLayers) * log1p(-opaqueFloor)
    let needed = ceil(target / log1p(-floor))
    return needed <= 32 ? UInt32(needed) : 0
  }

  private func attachRouteCoverage(_ pass: MTLRenderPassDescriptor, width: Int, height: Int) -> Bool
  {
    if routeCoverage?.width != width || routeCoverage?.height != height {
      let desc = MTLTextureDescriptor.texture2DDescriptor(
        pixelFormat: .stencil8, width: width,
        height: height, mipmapped: false)
      desc.textureType = .type2DMultisample
      desc.sampleCount = 4
      desc.storageMode = .memoryless
      desc.usage = .renderTarget
      routeCoverage = device?.makeTexture(descriptor: desc)
    }
    guard let routeCoverage else { return false }
    pass.stencilAttachment.texture = routeCoverage
    pass.stencilAttachment.loadAction = .clear
    pass.stencilAttachment.clearStencil = 0
    pass.stencilAttachment.storeAction = .dontCare
    return true
  }

  private func shadeGlobeMaterials(
    command: MTLCommandBuffer, time: Float, rowCount: Int
  ) -> (texture: MTLTexture, strokes: MTLBuffer, pipelines: MaterialPipelines)? {
    guard let device, let materialPipelines, let materialBuffers, rowCount > 0 else { return nil }
    if materialTable?.height != rowCount {
      // One period sampled linearly; the colour rows stay in their geometry insertion order.
      let samplesPerPeriod = 2_048
      let descriptor = MTLTextureDescriptor.texture2DDescriptor(
        pixelFormat: .rgba16Float, width: samplesPerPeriod, height: rowCount, mipmapped: false)
      descriptor.usage = [.shaderRead, .shaderWrite]
      descriptor.storageMode = .private
      materialTable = device.makeTexture(descriptor: descriptor)
    }
    guard let materialTable, let encoder = command.makeComputeCommandEncoder() else { return nil }
    let shade = materialPipelines.shade
    encoder.setComputePipelineState(shade)
    encoder.setBuffer(materialBuffers.rows, offset: 0, index: 0)
    var clock = time
    encoder.setBytes(&clock, length: MemoryLayout<Float>.stride, index: 1)
    encoder.setTexture(materialTable, index: 0)
    let width = shade.threadExecutionWidth
    encoder.dispatchThreadgroups(
      MTLSize(width: (materialTable.width + width - 1) / width, height: 1, depth: 1),
      threadsPerThreadgroup: MTLSize(width: width, height: 1, depth: 1))
    encoder.endEncoding()
    return (materialTable, materialBuffers.strokes, materialPipelines)
  }

  private struct StripPipelines {
    let classify, count, sum, emit: MTLComputePipelineState
    @MainActor init?(device: MTLDevice, library: MTLLibrary) async {
      func pipeline(_ name: String) async -> MTLComputePipelineState? {
        guard let function = library.makeFunction(name: name) else { return nil }
        return try? await prepareMetal { done in
          device.makeComputePipelineState(function: function, completionHandler: done)
        }
      }
      guard let classify = await pipeline("classifyAdaptive"),
        let count = await pipeline("countAdaptive"),
        let sum = await pipeline("sumAdaptive"), let emit = await pipeline("emitAdaptive")
      else { return nil }
      self.classify = classify
      self.count = count
      self.sum = sum
      self.emit = emit
    }
  }
  private struct StripMapKey: Equatable {
    let projection: ProjectionKey
    let scale, terrainBlend: Float
  }
  private var stripHome: SIMD2<Float>?
  private var stripPipelines: StripPipelines?
  private var stripMapKey: StripMapKey?
  private var stripOrder: Bool?
  private var stripMaps, stripOffsets, stripBlocks, stripIndices, stripArguments: MTLBuffer?

  private func prepareStrips(_ u: inout Uniforms, command: MTLCommandBuffer, reversed: Bool) -> Bool
  {
    let homeCamera = OrbitCamera()
    guard samples == 4, arcSegments == 64, let scene,
      scene.globeRouteCount >= SceneGeometry.denseRouteThreshold, scene.globeRouteCount < 1 << 24,
      stripHome == SIMD2(camera.longitude, camera.latitude), camera.radius == homeCamera.radius,
      camera.starRadius == homeCamera.starRadius, let projectionKey, let device,
      let p = stripPipelines, let projectedBuffer, let routeBuffer
    else { return false }
    let key = StripMapKey(
      projection: projectionKey, scale: u.screen.z,
      terrainBlend: u.options.z > 0.5 ? 0 : u.lens.w)
    if stripMapKey == key, stripOrder == reversed { return true }
    let routes = scene.globeRouteCount
    let blocks = (routes + 63) / 64
    let groups = scene.globeCurves.count * 16
    guard groups > 0 else { return false }
    func buffer(_ old: MTLBuffer?, bytes: Int) -> MTLBuffer? {
      if let old, old.length >= bytes { return old }
      return device.makeBuffer(length: bytes, options: .storageModePrivate)
    }
    // 65 pairs of ribbon vertices and two degenerate stitch indices per route at most.
    guard let maps = buffer(stripMaps, bytes: groups * 4),
      let local = buffer(stripOffsets, bytes: routes * 4),
      let offsets = buffer(stripBlocks, bytes: blocks * 4),
      let indices = buffer(stripIndices, bytes: routes * 132 * 4),
      let arguments = buffer(
        stripArguments, bytes: MemoryLayout<MTLDrawIndexedPrimitivesIndirectArguments>.stride)
    else { return false }
    stripMaps = maps
    stripOffsets = local
    stripBlocks = offsets
    stripIndices = indices
    stripArguments = arguments
    func dispatch(
      _ pipeline: MTLComputePipelineState, _ count: Int, width: Int? = nil,
      bind: (MTLComputeCommandEncoder) -> Void
    ) -> Bool {
      guard let encoder = command.makeComputeCommandEncoder() else { return false }
      encoder.setComputePipelineState(pipeline)
      bind(encoder)
      let width = width ?? pipeline.threadExecutionWidth
      encoder.dispatchThreadgroups(
        MTLSize(width: (count + width - 1) / width, height: 1, depth: 1),
        threadsPerThreadgroup: MTLSize(width: width, height: 1, depth: 1))
      encoder.endEncoding()
      return true
    }
    var groupCount = UInt32(groups)
    var routeCount = UInt32(routes)
    var blockCount = UInt32(blocks)
    var reverse: UInt32 = reversed ? 1 : 0
    let reclassify = stripMapKey != key
    // A later failure must not allow a partially rebuilt index buffer to be reused.
    stripOrder = nil
    if reclassify {
      stripMapKey = nil
      guard
        dispatch(
          p.classify, groups,
          bind: { encoder in
            encoder.setBytes(&u, length: MemoryLayout<Uniforms>.stride, index: 0)
            encoder.setBuffer(projectedBuffer, offset: 0, index: 1)
            encoder.setBuffer(maps, offset: 0, index: 2)
            encoder.setBytes(&groupCount, length: 4, index: 3)
          })
      else { return false }
    }
    guard
      dispatch(
        p.count, routes, width: 64,
        bind: { encoder in
          encoder.setBuffer(routeBuffer, offset: 0, index: 0)
          encoder.setBuffer(maps, offset: 0, index: 1)
          encoder.setBuffer(local, offset: 0, index: 2)
          encoder.setBuffer(offsets, offset: 0, index: 3)
          encoder.setBytes(&routeCount, length: 4, index: 4)
        }),
      dispatch(
        p.sum, 1, width: 1,
        bind: { encoder in
          encoder.setBuffer(offsets, offset: 0, index: 0)
          encoder.setBuffer(arguments, offset: 0, index: 1)
          encoder.setBytes(&blockCount, length: 4, index: 2)
        }),
      dispatch(
        p.emit, routes,
        bind: { encoder in
          encoder.setBuffer(routeBuffer, offset: 0, index: 0)
          encoder.setBuffer(maps, offset: 0, index: 1)
          encoder.setBuffer(local, offset: 0, index: 2)
          encoder.setBuffer(offsets, offset: 0, index: 3)
          encoder.setBuffer(indices, offset: 0, index: 4)
          encoder.setBytes(&routeCount, length: 4, index: 5)
          encoder.setBuffer(arguments, offset: 0, index: 6)
          encoder.setBytes(&reverse, length: 4, index: 7)
        })
    else { return false }
    stripMapKey = key
    stripOrder = reversed
    return true
  }

  private func globeUniforms(size: CGSize, scale: Float, blend: Float, time: Float) -> Uniforms {
    Uniforms(
      rotation: camera.rotation,
      lens: SIMD4(
        Float(size.width / max(1, size.height)),
        camera.radius * (1 - blend) + camera.starRadius * blend, OrbitCamera.tangent, blend),
      screen: SIMD4(
        Float(size.width), Float(size.height), scale, time),
      options: SIMD4(Float(arcSegments), highContrast ? 1 : 0, reduced ? 1 : 0, 0),
      starView: SIMD4(camera.starPan.x, camera.starPan.y, 0, 0))
  }

  private func encode(
    command: MTLCommandBuffer, target: MTLTexture, size: CGSize, scale: Float,
    blend: Float, time: Float
  ) -> Bool {
    guard let pipeline = pipelines[samples], let texture, let post,
      let scenePass = post.begin(
        width: target.width, height: target.height, samples: samples, bloomLevels: bloomLevels)
    else { return false }
    var uniforms = globeUniforms(size: size, scale: scale, blend: blend, time: time)
    let drawGlobeRoutes = blend < (reduced ? 1 : 0.5) && (scene?.globeRouteCount ?? 0) > 0
    if drawGlobeRoutes && !project(&uniforms, command: command) { return false }
    let linkCount = (scene?.routes.count ?? 0) - (scene?.globeRouteCount ?? 0)
    let drawLinks = blend > (reduced ? 0 : 0.5) && linkCount > 0
    let visibleCount =
      (drawGlobeRoutes ? (scene?.globeRouteCount ?? 0) : 0) + (drawLinks ? linkCount : 0)
    let dense =
      samples == 4 && arcSegments >= 48 && visibleCount >= SceneGeometry.denseRouteThreshold
    // At this endpoint only globe routes draw and their transition opacity is exactly one.
    // On transitions use the regular fragment shader even when the tail pass is available.
    let materials =
      dense && drawGlobeRoutes && blend == 0
      ? shadeGlobeMaterials(
        command: command, time: time, rowCount: scene?.globeMaterials.count ?? 0)
      : nil
    let estimatedTail =
      dense && drawGlobeRoutes && !drawLinks && !reduced
        && (blend != 0 || materials != nil) && scene?.globeTailEstimate != nil ? tailPass : nil
    var layers: UInt32 = 0
    if dense, reverseRoutes != nil, let scene {
      layers = Self.routeLayerLimit(
        blend, reduced: reduced, scene: scene, globe: drawGlobeRoutes, links: drawLinks,
        baseLayers: estimatedTail == nil ? Self.reverseBaseLayers : Self.estimatedTailBaseLayers)
    }
    let sky = skyCache?.textures(
      command: command, uniforms: &uniforms, land: texture, target: target,
      immediate: layers > 0 && window == nil)
    // shadeSky writes far depth on transitions after 0.001 and throughout the star phase.
    let flatDepth = blend > 0.001
    let reverse =
      layers > 0 && (flatDepth || sky != nil)
        && attachRouteCoverage(scenePass, width: target.width, height: target.height)
      ? reverseRoutes : nil
    let indexed =
      drawGlobeRoutes && prepareStrips(&uniforms, command: command, reversed: reverse != nil)
    uniforms.options.w = indexed ? 1 : 0
    if reverse != nil {
      if flatDepth {
        scenePass.colorAttachments[0].loadAction = .clear
        scenePass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 0)
      }
    }
    guard let encoder = command.makeRenderCommandEncoder(descriptor: scenePass) else {
      projectionKey = nil
      return false
    }
    encoder.setVertexBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 0)
    encoder.setFragmentBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 0)
    if reverse == nil || !flatDepth {
      encoder.setRenderPipelineState(
        reverse?.seed ?? (sky == nil ? pipeline.globe : pipeline.cachedSky))
      encoder.setDepthStencilState(globeDepth)
      encoder.setFragmentTexture(sky?.color ?? texture, index: 0)
      if let sky { encoder.setFragmentTexture(sky.depth, index: 1) }
      encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
    }
    encoder.setDepthStencilState(overlayDepth)
    if let benchmark {
      benchmark.globeRoutes = 0
      benchmark.starLinks = 0
    }
    if let scene, let routeBuffer, !scene.routes.isEmpty {
      encoder.setVertexBuffer(materials?.strokes ?? routeBuffer, offset: 0, index: 1)
      if let materials { encoder.setFragmentTexture(materials.texture, index: 2) }
      func draw(_ range: Range<Int>, segments: Int, style: MTLRenderPipelineState) {
        let count = arcSegments == 32 ? min(2000, range.count) : range.count
        if count > 0 {
          if let benchmark {
            if segments == 1 { benchmark.starLinks = count } else { benchmark.globeRoutes = count }
          }
          encoder.setRenderPipelineState(style)
          encoder.drawPrimitives(
            type: .triangleStrip, vertexStart: 0,
            vertexCount: 2 * (segments + 1), instanceCount: count,
            baseInstance: range.upperBound - count)
        }
      }
      func drawGlobe(_ style: MTLRenderPipelineState) {
        encoder.setVertexBuffer(projectedBuffer, offset: 0, index: 2)
        if indexed, let stripIndices, let stripArguments {
          benchmark?.globeRoutes = scene.globeRouteCount
          encoder.setRenderPipelineState(style)
          encoder.drawIndexedPrimitives(
            type: .triangleStrip, indexType: .uint32, indexBuffer: stripIndices,
            indexBufferOffset: 0,
            indirectBuffer: stripArguments, indirectBufferOffset: 0)
        } else {
          draw(0..<scene.globeRouteCount, segments: arcSegments, style: style)
        }
      }
      if let reverse {
        encoder.setDepthStencilState(reverse.stencil)
        encoder.setStencilReferenceValue(layers)
        // Original painter order is globe followed by links; reduced motion can show both.
        if drawLinks {
          var end = UInt32(scene.routes.count)
          encoder.setVertexBytes(&end, length: MemoryLayout<UInt32>.stride, index: 3)
          // Start at instance zero so end-1-instance selects the last link down to the first.
          draw(0..<linkCount, segments: 1, style: reverse.links)
        }
        if drawGlobeRoutes {
          var end = UInt32(scene.globeRouteCount)
          encoder.setVertexBytes(&end, length: MemoryLayout<UInt32>.stride, index: 3)
          drawGlobe(materials?.pipelines.reverse ?? reverse.under)
        }
      } else {
        if drawGlobeRoutes {
          drawGlobe(materials?.pipelines.forward ?? pipeline.routes)
        }
        if drawLinks {
          draw(scene.globeRouteCount..<scene.routes.count, segments: 1, style: pipeline.links)
        }
      }
    }
    if let reverse {
      if let estimatedTail, var color = scene?.globeTailEstimate {
        encoder.setRenderPipelineState(estimatedTail.pipeline)
        encoder.setDepthStencilState(estimatedTail.stencil)
        encoder.setStencilReferenceValue(layers)
        encoder.setFragmentBytes(&color, length: MemoryLayout<SIMD4<Float>>.stride, index: 4)
        encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
      }
      encoder.setDepthStencilState(nil)
      encoder.setRenderPipelineState(sky == nil ? reverse.uncachedBackground : reverse.background)
      encoder.setFragmentTexture(sky?.color ?? texture, index: 0)
      encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
      encoder.setDepthStencilState(overlayDepth)
    }
    if let scene, let pointBuffer, !scene.nodes.isEmpty {
      encoder.setRenderPipelineState(reverse?.points ?? pipeline.points)
      encoder.setVertexBuffer(pointBuffer, offset: 0, index: 1)
      let start = blend >= (reduced ? 1 : 0.3) ? scene.globeNodeCount : 0
      let end = blend > 0 ? scene.nodes.count : scene.globeNodeCount
      if end > start {
        encoder.drawPrimitives(type: .point, vertexStart: start, vertexCount: end - start)
      }
    }
    encoder.endEncoding()
    guard let final = post.compositeScene(command, target: target) else {
      projectionKey = nil
      return false
    }
    if let scene, blend == 0 || blend == 1 {
      let limit = blend == 1 ? 20 : (arcSegments >= 64 ? 12 : (arcSegments >= 48 ? 8 : 4))
      labelRenderer?.draw(
        encoder: final, target: target, scene: scene, camera: camera,
        stars: blend == 1, scale: CGFloat(scale), limit: limit, selected: key?.options.selection,
        hovered: hovered, enabled: drawLabels)
    }
    final.endEncoding()
    return true
  }

  #if DEBUG
    func renderSnapshot(blend: Float, time: Float) throws -> CGImage {
      if let latest = pending {
        requestEpoch &+= 1
        pending = nil
        guard install(latest, geometry: latest.build()) else { throw SnapshotError.allocation }
      }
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
      guard
        encode(
          command: command, target: target, size: CGSize(width: width, height: height), scale: 1,
          blend: blend, time: time),
        let blit = command.makeBlitCommandEncoder()
      else {
        projectionKey = nil
        throw SnapshotError.encoding
      }
      blit.copy(
        from: target, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
        sourceSize: MTLSize(width: width, height: height, depth: 1), to: buffer,
        destinationOffset: 0,
        destinationBytesPerRow: row, destinationBytesPerImage: row * height)
      if buffer.storageMode == .managed { blit.synchronize(resource: buffer) }
      blit.endEncoding()
      command.commit()
      command.waitUntilCompleted()
      if let error = command.error {
        projectionKey = nil
        throw error
      }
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

// The analytic sky is independent of traffic, selection and the animation clock.
// Reuse its full-resolution linear color and depth only while its inputs agree.
@MainActor private final class SkyCache {
  struct Layer {
    let color: MTLTexture
    let depth: MTLTexture
  }

  private struct Key: Equatable {
    let rotation, lens, options: SIMD4<Float>
    let screen: SIMD3<Float>
  }

  private let device: MTLDevice
  private let pipeline: MTLRenderPipelineState
  private var lastRequested: Key?
  private var stored: Key?
  private var layer: Layer?
  private var writer: MTLCommandBuffer?

  init(device: MTLDevice, library: MTLLibrary) async throws {
    self.device = device
    let desc = MTLRenderPipelineDescriptor()
    desc.vertexFunction = library.makeFunction(name: "skyVertex")
    desc.fragmentFunction = library.makeFunction(name: "storeSky")
    desc.colorAttachments[0].pixelFormat = .rgba16Float
    desc.colorAttachments[1].pixelFormat = .r32Float
    pipeline = try await prepareMetal { done in
      device.makeRenderPipelineState(descriptor: desc, completionHandler: done)
    }
  }

  func textures(
    command: MTLCommandBuffer, uniforms: inout Uniforms, land: MTLTexture,
    target: MTLTexture, immediate: Bool = false
  ) -> Layer? {
    let stars = uniforms.lens.w == 1
    guard stars || uniforms.lens.w == 0 else { return nil }
    let key = Key(
      rotation: stars ? .zero : uniforms.rotation,
      lens: stars ? SIMD4(0, 0, 0, 1) : uniforms.lens,
      options: stars ? .zero : uniforms.options,
      screen: SIMD3(uniforms.screen.x, uniforms.screen.y, uniforms.screen.z))
    if stored == key, let layer {
      if writer?.status == .completed { writer = nil }
      if writer?.status != .notEnqueued && writer?.status != .error { return layer }
    }
    // Leave moving cameras on the original single-pass path. Begin caching
    // when two successive frames request the same stationary background.
    if lastRequested != key {
      lastRequested = key
      if !immediate { return nil }
    }
    if layer?.color.width != target.width || layer?.color.height != target.height {
      func texture(_ format: MTLPixelFormat) -> MTLTexture? {
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(
          pixelFormat: format, width: target.width, height: target.height, mipmapped: false)
        descriptor.usage = [.renderTarget, .shaderRead]
        descriptor.storageMode = .private
        return device.makeTexture(descriptor: descriptor)
      }
      guard let color = texture(.rgba16Float), let depth = texture(.r32Float) else { return nil }
      layer = Layer(color: color, depth: depth)
      stored = nil
    }
    guard let layer else { return nil }
    let pass = MTLRenderPassDescriptor()
    for (index, texture) in [layer.color, layer.depth].enumerated() {
      let attachment = pass.colorAttachments[index]!
      attachment.texture = texture
      attachment.loadAction = .dontCare
      attachment.storeAction = .store
    }
    guard let encoder = command.makeRenderCommandEncoder(descriptor: pass) else { return nil }
    encoder.setRenderPipelineState(pipeline)
    encoder.setFragmentTexture(land, index: 0)
    encoder.setFragmentBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 0)
    encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
    encoder.endEncoding()
    writer = command
    stored = key
    return layer
  }
}
