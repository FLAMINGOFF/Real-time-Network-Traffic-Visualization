import AppKit
import ImageIO
import MetalKit
import MetalPerformanceShaders
import XCTest

@testable import NetGlobe

final class RenderSnapshotTests: XCTestCase {
  private let testDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
  private var build: URL {
    testDir.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .appendingPathComponent("build")
  }

  private func fixture(stress: Bool) -> TrafficFrame {
    let appCount = stress ? 40 : 3
    let nodeCount = stress ? 125 : 8
    var f = TrafficFrame(
      sequence: stress ? 50 : 300, home: Coordinate(latitude: 35, longitude: -35))
    for i in 0..<appCount {
      let angle = Float(i) * 2 * .pi / Float(appCount)
      f.apps.append(
        AppRow(
          id: UInt32(i + 1), name: "Fixture \(i)", group: "synthetic:\(i)", iconPath: "",
          color: i, up: 1000, down: 2000, flows: nodeCount, risk: 0, spark: [],
          star: SIMD3(0.45 * cos(angle), 0.45 * sin(angle), 0)))
    }
    for i in 0..<nodeCount {
      let angle = Float(i) * 2 * .pi / Float(nodeCount)
      let coord = Coordinate(
        latitude: Float((i * 51) % 128) - 55, longitude: Float((i * 79) % 311) - 155)
      let id = UInt64(i + 1)
      f.places.append(
        Place(
          id: id, label: "Location \(i)", coordinate: coord, kind: i % 7 == 0 ? 1 : 0,
          up: 234, down: 938, risk: i == 3 ? 3 : 0, flows: appCount))
      f.stars.append(
        Star(
          id: id, label: "Service \(i)", position: SIMD3(0.87 * cos(angle), 0.87 * sin(angle), 0),
          anchor: coord, up: 234, down: 938))
      for a in f.apps {
        f.routes.append(
          Route(
            id: UInt64(f.routes.count + 1), app: a.id, place: id, up: 234, down: 938, flows: 1,
            risk: i == 3 ? 3 : 0))
        if !stress || f.links.count < 3000 {
          f.links.append(StarLink(app: a.id, star: id, up: 234, down: 938, risk: 0))
        }
      }
    }
    return f
  }

  func testTrafficRankingDoesNotInvalidateGlobeCurveSlots() {
    func geometry(_ frame: TrafficFrame) -> SceneGeometry {
      SceneGeometry(
        frame: frame, hidden: [], focused: nil, selection: nil, alternate: false,
        search: "", homeOverride: nil)
    }
    var frame = fixture(stress: false)
    let first = geometry(frame)
    frame.places.reverse()
    frame.routes.reverse()
    let next = geometry(frame)
    XCTAssertEqual(first.globeCurves, next.globeCurves)
    let firstSlots = first.routes.prefix(first.globeRouteCount).map { $0.rates.z }
    XCTAssertEqual(
      next.routes.prefix(next.globeRouteCount).map { $0.rates.z }, Array(firstSlots.reversed()))
    XCTAssertEqual(next.arcs.map(\.selection), frame.routes.map { .route($0.id) })
    XCTAssertEqual(
      next.targets.filter { !$0.star }.map(\.selection), frame.places.map { .place($0.id) })
  }

  func testDenseGlobeMaterialTablePreservesStrokeOrderUpTo256Rows() {
    var frame = fixture(stress: true)
    frame.apps = (1...257).map { id in
      AppRow(
        id: UInt32(id), name: "App \(id)", group: "", iconPath: "", color: 0, up: 1, down: 1,
        flows: 1, risk: 0, spark: [], star: .zero, customColor: UInt32(0x102000 + id))
    }
    // Each app supplies one distinct material. Rates on either side of the shader's cutoff
    // cover both single directions, both enabled and neither enabled.
    frame.routes = frame.routes.enumerated().map { index, route in
      let id = index % frame.apps.count + 1
      return Route(
        id: route.id, app: UInt32(id), place: route.place, up: id & 1 == 0 ? 0.001 : 0.0009,
        down: id & 2 == 0 ? 0.001 : 0.0009, flows: 1, risk: 0)
    }
    func geometry(hiding hidden: Set<UInt32>) -> SceneGeometry {
      SceneGeometry(
        frame: frame, hidden: hidden, focused: nil, selection: nil, alternate: false,
        search: "", homeOverride: nil)
    }

    let supported = geometry(hiding: [257])
    XCTAssertEqual(supported.globeMaterials.count, 256)
    XCTAssertEqual(supported.materialStrokes.count, supported.globeRouteCount)
    guard supported.globeMaterials.count == 256 else { return }
    let pairs = zip(supported.materialStrokes, supported.routes.prefix(supported.globeRouteCount))
    for (index, pair) in pairs.enumerated() {
      let (stroke, route) = pair
      XCTAssertEqual(Int(stroke.row), index % 256)
      XCTAssertEqual(stroke.width, route.start.w)
      XCTAssertEqual(stroke.curve, UInt32(route.rates.z))
      let material = supported.globeMaterials[index % 256]
      XCTAssertEqual(material.color, route.color)
      let directions: UInt32 = (route.rates.x >= 0.001 ? 1 : 0) | (route.rates.y >= 0.001 ? 2 : 0)
      XCTAssertEqual(material.directions, directions)
    }

    let overflow = geometry(hiding: [])
    XCTAssertEqual(overflow.globeRouteCount, frame.routes.count)
    XCTAssertTrue(overflow.materialStrokes.isEmpty)
    XCTAssertTrue(overflow.globeMaterials.isEmpty)
  }

  @MainActor
  func testPreparedStarLabelMatchesSynchronousRenderingAndRejectsOtherScales() async throws {
    guard let device = MTLCreateSystemDefaultDevice() else { throw XCTSkip("Metal unavailable") }
    let library = try XCTUnwrap(device.makeDefaultLibrary())
    let queue = try XCTUnwrap(device.makeCommandQueue())
    let direct = try await GlobeLabels(device: device, library: library)
    let staged = try await GlobeLabels(device: device, library: library)
    let camera = OrbitCamera()

    func geometry(_ name: String) -> SceneGeometry {
      var frame = TrafficFrame(sequence: 1)
      frame.apps = [
        AppRow(
          id: 1, name: name, group: "test", iconPath: "", color: 1, up: 1, down: 1,
          flows: 1, risk: 0, spark: [], star: .zero)
      ]
      return SceneGeometry(
        frame: frame, hidden: [], focused: nil, selection: nil,
        alternate: false, search: "", homeOverride: nil)
    }

    func draw(_ labels: GlobeLabels, _ scene: SceneGeometry, at scale: CGFloat) throws -> Data {
      let width = 640
      let height = 400
      let stride = width * 4
      let descriptor = MTLTextureDescriptor.texture2DDescriptor(
        pixelFormat: .bgra8Unorm_srgb, width: width, height: height, mipmapped: false)
      descriptor.usage = .renderTarget
      descriptor.storageMode = .private
      let target = try XCTUnwrap(device.makeTexture(descriptor: descriptor))
      let pass = MTLRenderPassDescriptor()
      pass.colorAttachments[0].texture = target
      pass.colorAttachments[0].loadAction = .clear
      pass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 0)
      pass.colorAttachments[0].storeAction = .store
      let command = try XCTUnwrap(queue.makeCommandBuffer())
      let encoder = try XCTUnwrap(command.makeRenderCommandEncoder(descriptor: pass))
      labels.invalidateLayout()
      labels.draw(
        encoder: encoder, target: target, scene: scene, camera: camera, stars: true,
        scale: scale, limit: 20, selected: nil, hovered: nil, enabled: true)
      encoder.endEncoding()
      let bytes = try XCTUnwrap(
        device.makeBuffer(length: stride * height, options: .storageModeShared))
      let blit = try XCTUnwrap(command.makeBlitCommandEncoder())
      blit.copy(
        from: target, sourceSlice: 0, sourceLevel: 0, sourceOrigin: .init(x: 0, y: 0, z: 0),
        sourceSize: .init(width: width, height: height, depth: 1), to: bytes,
        destinationOffset: 0, destinationBytesPerRow: stride,
        destinationBytesPerImage: stride * height)
      blit.endEncoding()
      command.commit()
      command.waitUntilCompleted()
      XCTAssertEqual(command.status, .completed)
      return Data(bytes: bytes.contents(), count: stride * height)
    }

    let before = geometry("Existing")
    _ = try draw(direct, before, at: 2)
    _ = try draw(staged, before, at: 2)
    let text = "新しい接続 • Café 42"
    let next = geometry(text)
    let request = try XCTUnwrap(staged.preparation(camera: camera))
    let prepared = await Task.detached { request.rasterize(next) }.value
    let bitmap = try XCTUnwrap(prepared.bitmap(for: text, scale: 2))
    XCTAssertEqual(bitmap.size.width * 2, CGFloat(bitmap.width))
    XCTAssertEqual(bitmap.size.height * 2, CGFloat(bitmap.height))
    XCTAssertEqual(bitmap.pixels.count, bitmap.width * bitmap.height * 2)
    XCTAssertNil(prepared.bitmap(for: text, scale: 1))
    staged.install(prepared)
    let expected2x = try draw(direct, next, at: 2)
    XCTAssertTrue(expected2x.contains { $0 != 0 })
    XCTAssertTrue(try draw(staged, next, at: 2) == expected2x)
    let expected1x = try draw(direct, next, at: 1)
    XCTAssertNotEqual(expected2x, expected1x)
    XCTAssertTrue(try draw(staged, next, at: 1) == expected1x)
  }

  @MainActor
  private func surface() async throws -> GlobeSurface {
    guard let gpu = MTLCreateSystemDefaultDevice() else {
      throw XCTSkip("Metal device unavailable")
    }
    let surface = GlobeSurface(frame: .zero, device: gpu)
    await surface.waitForRenderer()
    surface.isPaused = true
    XCTAssertNil(surface.failure)
    return surface
  }

  @MainActor
  func testHighBloomPreservesCenterLineWhileResizing() async throws {
    guard let device = MTLCreateSystemDefaultDevice(), MPSSupportsMTLDevice(device) else {
      throw XCTSkip("Metal Performance Shaders unavailable")
    }
    let library = try XCTUnwrap(device.makeDefaultLibrary())
    let supportsPair =
      library.makeFunction(name: "extractBloomPyramid").flatMap {
        try? device.makeComputePipelineState(function: $0)
      } != nil
    let post = try await GlobePostProcessing(device: device, library: library)
    let queue = try XCTUnwrap(device.makeCommandQueue())
    // 1606 gives source widths 803 and 401. Both have one center column.
    // Exercise both transitions between full and reduced grids on the same renderer.
    for (width, height, vertical, pairable) in [
      (1600, 1000, true, true), (1606, 1000, true, false), (1000, 1607, false, false),
      (1607, 1001, true, false), (1, 1, true, false), (1601, 1000, false, true),
      (1600, 1000, true, true),
    ] {
      let name = "\(width)×\(height)"
      let pass = try XCTUnwrap(post.begin(width: width, height: height, samples: 1, bloomLevels: 2))
      let paired = pairable && supportsPair
      let scales = paired ? [4, 8] : [2, 4]
      let filters = post.bloomFilterConfiguration
      XCTAssertEqual(
        filters.map(\.size), scales.map { SIMD2(max(1, width / $0), max(1, height / $0)) }, name)
      XCTAssertEqual(filters.map(\.sigma), paired ? [0.9014, 2.9686] : [2, 6], name)

      let hdr = try XCTUnwrap(pass.colorAttachments[0].texture)
      pass.colorAttachments[0].loadAction = .clear
      pass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 1)
      let command = try XCTUnwrap(queue.makeCommandBuffer())
      try XCTUnwrap(command.makeRenderCommandEncoder(descriptor: pass)).endEncoding()
      let line = MTLSize(width: vertical ? 1 : width, height: vertical ? height : 1, depth: 1)
      let pitch = (line.width * 8 + 255) / 256 * 256
      let stripe = try XCTUnwrap(
        device.makeBuffer(length: pitch * line.height, options: .storageModeShared))
      // 0x4800 is 8.0 in half precision. Only this single row or column contains light.
      stripe.contents().initializeMemory(
        as: UInt16.self, repeating: 0x4800, count: stripe.length / 2)
      let upload = try XCTUnwrap(command.makeBlitCommandEncoder())
      upload.copy(
        from: stripe, sourceOffset: 0, sourceBytesPerRow: pitch,
        sourceBytesPerImage: stripe.length, sourceSize: line, to: hdr, destinationSlice: 0,
        destinationLevel: 0,
        destinationOrigin: MTLOrigin(
          x: vertical ? width / 2 : 0, y: vertical ? 0 : height / 2, z: 0))
      upload.endEncoding()

      let format = MTLTextureDescriptor.texture2DDescriptor(
        pixelFormat: .bgra8Unorm_srgb, width: width, height: height, mipmapped: false)
      format.usage = .renderTarget
      let target = try XCTUnwrap(device.makeTexture(descriptor: format))
      try XCTUnwrap(post.compositeScene(command, target: target)).endEncoding()
      let pixel = try XCTUnwrap(device.makeBuffer(length: 256, options: .storageModeShared))
      let readback = try XCTUnwrap(command.makeBlitCommandEncoder())
      // Except for the one-pixel target this texel is black in the source HDR texture.
      let x = min(width - 1, width / 2 + (vertical ? 3 : 0))
      let y = min(height - 1, height / 2 + (vertical ? 0 : 3))
      readback.copy(
        from: target, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(x: x, y: y, z: 0),
        sourceSize: MTLSize(width: 1, height: 1, depth: 1), to: pixel, destinationOffset: 0,
        destinationBytesPerRow: 256, destinationBytesPerImage: 256)
      readback.endEncoding()
      await withCheckedContinuation { continuation in
        command.addCompletedHandler { @Sendable _ in continuation.resume() }
        command.commit()
      }
      XCTAssertNil(command.error, name)
      XCTAssertGreaterThan(pixel.contents().load(as: UInt8.self), 0, name)
    }
  }

  @MainActor
  func testRealMetalRenderingProducesAnImage() async throws {
    let renderer = try await surface()
    renderer.update(
      frame: fixture(stress: false), selection: nil, hidden: [], focused: nil, search: "",
      stars: false,
      paused: true, reduced: true, autoRotate: false, alternate: false, reset: 1, home: nil)
    let image = try renderer.renderSnapshot(blend: 0, time: 0)
    let values = try pixels(image)
    XCTAssertGreaterThan(Set(values).count, 32)
  }

  @MainActor
  func testRenderReferenceScenes() async throws {
    #if arch(arm64)
      struct Scene {
        let name: String
        var blend: Float = 0
        var quality = "high"
        var alternate = false
        var reduced = false
        var contrast = false
        var stress = false
        var freshRenderer = false
      }
      let sharedRenderer = try await surface()
      let scenes = [
        Scene(name: "globe-high"),
        Scene(name: "globe-low", quality: "low"),
        Scene(name: "stars", blend: 1),
        Scene(name: "transition", blend: 0.5),
        Scene(name: "accessible-palette", alternate: true),
        Scene(name: "reduced-motion", reduced: true),
        Scene(name: "increased-contrast", contrast: true),
        Scene(name: "stress-5k", stress: true),
        // These original 4× references each started with a fresh camera and label layout.
        Scene(name: "dense-transition-025", blend: 0.25, stress: true, freshRenderer: true),
        Scene(name: "dense-transition-075", blend: 0.75, stress: true, freshRenderer: true),
        Scene(name: "dense-stars", blend: 1, stress: true, freshRenderer: true),
      ]
      let references = Bundle(for: RenderSnapshotTests.self)
      let capture = FileManager.default.fileExists(
        atPath: build.appendingPathComponent("record-render-snapshots").path)
      let output = build.appendingPathComponent("snapshots")
      if capture {
        try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
      }
      for scene in scenes {
        let name = scene.name
        let renderer = scene.freshRenderer ? try await surface() : sharedRenderer
        let frame = fixture(stress: scene.stress)
        if scene.stress {
          XCTAssertEqual(frame.routes.count, 5_000, name)
          XCTAssertEqual(frame.links.count, 3_000, name)
        }
        renderer.update(
          frame: frame, selection: nil, hidden: [], focused: nil, search: "",
          stars: scene.blend == 1,
          paused: true, reduced: scene.reduced, autoRotate: false, alternate: scene.alternate,
          reset: 1, home: nil, quality: scene.quality, contrast: scene.contrast)
        let image = try renderer.renderSnapshot(blend: scene.blend, time: 12)
        let png = try XCTUnwrap(
          NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]))
        if capture {
          try png.write(to: output.appendingPathComponent(name + ".png"), options: .atomic)
        }
        let url = try XCTUnwrap(references.url(forResource: name, withExtension: "png"), name)
        let refSource = try XCTUnwrap(CGImageSourceCreateWithURL(url as CFURL, nil), url.path)
        let ref = try XCTUnwrap(CGImageSourceCreateImageAtIndex(refSource, 0, nil))
        let reference = try pixels(ref)
        let actual = try pixels(image)
        XCTAssertEqual(actual.count, reference.count, name)
        guard actual.count == reference.count else { continue }
        var outliers = 0
        var totalDifference = 0
        for i in stride(from: 0, to: actual.count, by: 4) {
          var worst = 0
          for c in 0..<4 {
            let delta = abs(Int(reference[i + c]) - Int(actual[i + c]))
            totalDifference += delta
            worst = max(worst, delta)
          }
          if worst > 2 { outliers += 1 }
        }
        XCTAssertLessThanOrEqual(Double(outliers) / Double(actual.count / 4), 0.005, name)
        XCTAssertLessThanOrEqual(Double(totalDifference) / Double(actual.count), 0.5, name)
      }
    #else
      throw XCTSkip("Reference images are captured and compared on arm64.")
    #endif
  }

  private func pixels(_ image: CGImage) throws -> [UInt8] {
    let w = image.width
    let h = image.height
    var bytes = [UInt8](repeating: 0, count: w * h * 4)
    try bytes.withUnsafeMutableBytes { raw in
      let ctx = try XCTUnwrap(
        CGContext(
          data: raw.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
          space: CGColorSpace(name: CGColorSpace.sRGB)!,
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    }
    return bytes
  }
}
