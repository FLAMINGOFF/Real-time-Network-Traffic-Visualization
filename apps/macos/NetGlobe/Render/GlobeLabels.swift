import Accelerate
import AppKit
import CoreText
import Metal
import simd

private struct TextQuad {
  var bounds, atlas: SIMD4<Float>
}

@MainActor final class GlobeLabels {
  fileprivate struct Label: Sendable {
    let size: CGSize
    let atlas: SIMD4<Float>
  }
  // Core Text permits sharing immutable fonts across threads. Layout objects such as CTLine
  // stay with their creating rasterizer.
  fileprivate struct Font: @unchecked Sendable {
    let value: CTFont
  }
  private static let font = Font(value: NSFont.systemFont(ofSize: 11, weight: .medium) as CTFont)
  private let rasterizer = LabelRasterizer(font: GlobeLabels.font.value)
  private var prepared: Prepared?
  private var measurements: [String: LabelRasterizer.Measurement] = [:]
  private let pipeline: MTLRenderPipelineState
  private let device: MTLDevice
  private var texture: MTLTexture?
  private var cache: [String: Label] = [:]
  private let dimension = 2048
  private var x = 0, y = 0, rowHeight = 0
  private var scale: CGFloat = 0
  private var previous: [Selection: Int] = [:]
  private struct LayoutKey: Equatable {
    let stars: Bool
    let camera: SIMD3<Float>
    let pixels: SIMD2<Int>
    let scale: CGFloat
    let limit: Int
    let selected, hovered: Selection?
    let enabled: Bool
  }
  private var layoutKey: LayoutKey?
  private var quads: [TextQuad] = []
  private static let placementOrder = [
    [0, 1, 2, 3], [1, 0, 2, 3], [2, 0, 1, 3], [3, 0, 1, 2],
  ]

  struct Prepared: Sendable {
    fileprivate let scale: CGFloat
    fileprivate var images: [String: GlobeLabelBitmap] = [:]

    func bitmap(for text: String, scale: CGFloat) -> GlobeLabelBitmap? {
      self.scale == scale ? images[text] : nil
    }
  }

  struct Preparation: Sendable {
    fileprivate let font: Font
    fileprivate let camera: OrbitCamera
    fileprivate let bounds: CGRect
    fileprivate let scale: CGFloat
    fileprivate let resident: [String: Label]

    func rasterize(_ scene: SceneGeometry) -> Prepared {
      // The next layout decides which bitmaps enter the atlas. Limit speculative work to
      // the highest-ranked visible candidates and at most half a MiB per prepared scene.
      let rasterizer = LabelRasterizer(font: font.value)
      let interior = bounds.insetBy(dx: 8, dy: 8)
      var result = Prepared(scale: scale)
      var bytes = 0
      var attempts = 0
      for target in scene.labelTargets where target.star {
        let text = target.label
        guard resident[text] == nil, result.images[text] == nil,
          let point = camera.project(target.position, rect: bounds, star: true),
          interior.contains(point)
        else { continue }
        attempts += 1
        let measured = rasterizer.measure(text, scale: scale)
        let length = measured.width * measured.height * 2
        if bytes + length <= 512 * 1024, let pixels = rasterizer.pixels(measured, scale: scale) {
          result.images[text] = GlobeLabelBitmap(
            size: measured.size, width: measured.width, height: measured.height, pixels: pixels)
          bytes += pixels.count
        }
        if attempts == 24 || bytes == 512 * 1024 { break }
      }
      return result
    }
  }

  func install(_ result: Prepared?) {
    prepared = result?.scale == scale ? result : nil
  }

  func preparation(camera: OrbitCamera) -> Preparation? {
    guard let key = layoutKey, key.stars, key.enabled, key.selected == nil, key.hovered == nil,
      scale > 0, key.scale == scale
    else { return nil }
    let bounds = CGRect(
      x: 0, y: 0, width: CGFloat(key.pixels.x) / scale,
      height: CGFloat(key.pixels.y) / scale)
    return Preparation(
      font: Self.font, camera: camera, bounds: bounds, scale: scale, resident: cache)
  }

  func invalidateLayout() { layoutKey = nil }
  func resetPlacement() {
    invalidateLayout()
    previous.removeAll(keepingCapacity: true)
  }

  init(device: MTLDevice, library: MTLLibrary) async throws {
    self.device = device
    let desc = MTLRenderPipelineDescriptor()
    desc.vertexFunction = library.makeFunction(name: "labelVertex")
    desc.fragmentFunction = library.makeFunction(name: "labelFragment")
    let attachment = desc.colorAttachments[0]!
    attachment.pixelFormat = .bgra8Unorm_srgb
    attachment.isBlendingEnabled = true
    attachment.sourceRGBBlendFactor = .one
    attachment.destinationRGBBlendFactor = .oneMinusSourceAlpha
    attachment.sourceAlphaBlendFactor = .one
    attachment.destinationAlphaBlendFactor = .oneMinusSourceAlpha
    pipeline = try await prepareMetal { done in
      device.makeRenderPipelineState(descriptor: desc, completionHandler: done)
    }
  }
  private func reset(_ scale: CGFloat) -> Bool {
    let desc = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: .rg8Unorm, width: dimension, height: dimension, mipmapped: false)
    desc.storageMode = device.supportsFamily(.apple1) ? .shared : .managed
    desc.usage = .shaderRead
    guard let replacement = device.makeTexture(descriptor: desc) else { return false }
    invalidateLayout()
    if self.scale != scale {
      measurements.removeAll(keepingCapacity: true)
      if prepared?.scale != scale { prepared = nil }
    }
    self.scale = scale
    texture = replacement
    cache = [:]
    x = 0
    y = 0
    rowHeight = 0
    return true
  }

  private func measure(_ text: String) -> LabelRasterizer.Measurement {
    if let saved = measurements[text] { return saved }
    let value = rasterizer.measure(text, scale: scale)
    if measurements.count == 256 { measurements.removeAll(keepingCapacity: true) }
    measurements[text] = value
    return value
  }

  private func glyphs(_ text: String) -> Label? {
    if let saved = cache[text] { return saved }
    if let bitmap = prepared?.bitmap(for: text, scale: scale) {
      return store(text, size: bitmap.size, width: bitmap.width, height: bitmap.height) {
        bitmap.pixels
      }
    }
    let measured = measure(text)
    return store(text, size: measured.size, width: measured.width, height: measured.height) {
      rasterizer.pixels(measured, scale: scale)
    }
  }

  private func store(
    _ text: String, size: CGSize, width w: Int, height h: Int, pixels: () -> [UInt8]?
  ) -> Label? {
    guard w < dimension && h < dimension, let texture else { return nil }
    if x + w + 1 > dimension {
      x = 0
      y += rowHeight + 1
      rowHeight = 0
    }
    // Rebuild on the next frame so quads already placed this frame keep their atlas.
    guard y + h + 1 <= dimension else { return nil }
    guard let pixels = pixels() else { return nil }
    pixels.withUnsafeBytes {
      if let ptr = $0.baseAddress {
        texture.replace(
          region: MTLRegionMake2D(x, y, w, h), mipmapLevel: 0, withBytes: ptr, bytesPerRow: w * 2)
      }
    }
    let div = Float(dimension)
    let entry = Label(
      size: size,
      atlas: SIMD4(Float(x) / div, Float(y) / div, Float(w) / div, Float(h) / div))
    cache[text] = entry
    x += w + 1
    rowHeight = max(rowHeight, h)
    return entry
  }

  func draw(
    encoder: MTLRenderCommandEncoder, target: MTLTexture, scene: SceneGeometry, camera: OrbitCamera,
    stars: Bool, scale: CGFloat, limit: Int, selected: Selection?, hovered: Selection?,
    enabled: Bool
  ) {
    let labels = AppSignposts.render.beginInterval(
      "labels", id: AppSignposts.render.makeSignpostID())
    defer { AppSignposts.render.endInterval("labels", labels) }
    if self.scale != scale || y + rowHeight + 64 >= dimension || texture == nil {
      guard reset(scale) else { return }
    }
    let key = LayoutKey(
      stars: stars,
      camera: stars
        ? SIMD3(camera.starPan, camera.starRadius)
        : SIMD3(camera.longitude, camera.latitude, camera.radius),
      pixels: SIMD2(target.width, target.height), scale: scale, limit: limit, selected: selected,
      hovered: hovered, enabled: enabled)
    if layoutKey != key {
      updateLayout(key: key, scene: scene, camera: camera)
    }
    guard !quads.isEmpty, let texture else { return }
    encoder.setRenderPipelineState(pipeline)
    encoder.setFragmentTexture(texture, index: 0)
    quads.withUnsafeBytes { bytes in
      guard let p = bytes.baseAddress else { return }
      encoder.setVertexBytes(p, length: bytes.count, index: 0)
    }
    encoder.drawPrimitives(
      type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: quads.count)
  }

  private func updateLayout(key: LayoutKey, scene: SceneGeometry, camera: OrbitCamera) {
    let bounds = CGRect(
      x: 0, y: 0, width: CGFloat(key.pixels.x) / key.scale,
      height: CGFloat(key.pixels.y) / key.scale)
    let interior = bounds.insetBy(dx: 8, dy: 8)
    var occupied: [CGRect] = []
    var placed: [Selection: Int] = [:]
    quads.removeAll(keepingCapacity: true)
    let candidates = scene.labelTargets
    let important =
      key.selected == nil && key.hovered == nil
      ? [] : candidates.filter { $0.selection == key.selected || $0.selection == key.hovered }
    let count = key.limit + important.count
    occupied.reserveCapacity(count)
    placed.reserveCapacity(count)
    quads.reserveCapacity(count)
    var allGlyphsReady = true
    func place(_ t: PickTarget) {
      guard t.star == key.stars, placed[t.selection] == nil,
        let p = camera.project(t.position, rect: bounds, star: key.stars), interior.contains(p)
      else { return }
      let size =
        cache[t.label]?.size ?? prepared?.bitmap(for: t.label, scale: scale)?.size
        ?? measure(t.label).size
      let w = size.width
      let h = size.height
      for i in Self.placementOrder[previous[t.selection] ?? 0] {
        let offset: CGPoint
        switch i {
        case 0: offset = CGPoint(x: 8, y: -h / 2)
        case 1: offset = CGPoint(x: -w - 8, y: -h / 2)
        case 2: offset = CGPoint(x: -w / 2, y: 8)
        default: offset = CGPoint(x: -w / 2, y: -h - 8)
        }
        let box = CGRect(
          origin: CGPoint(x: p.x + offset.x, y: p.y + offset.y), size: size)
        guard interior.contains(box), !occupied.contains(where: { $0.intersects(box) }) else {
          continue
        }
        guard let label = glyphs(t.label) else {
          allGlyphsReady = false
          return
        }
        occupied.append(box.insetBy(dx: -2, dy: -2))
        placed[t.selection] = i
        let rect = SIMD4(
          Float(box.minX / bounds.width), Float(box.minY / bounds.height),
          Float(box.width / bounds.width), Float(box.height / bounds.height))
        quads.append(TextQuad(bounds: rect, atlas: label.atlas))
        break
      }
    }
    for t in important {
      if quads.count >= count { break }
      place(t)
    }
    if key.enabled {
      for t in candidates {
        if quads.count >= count { break }
        place(t)
      }
    }
    previous = placed
    // A transient atlas or glyph allocation failure must be retried on the next draw.
    layoutKey = allGlyphsReady ? key : nil
  }
}

struct GlobeLabelBitmap: Sendable {
  let size: CGSize
  let width, height: Int
  let pixels: [UInt8]
}

private struct LabelRasterizer {
  struct Measurement {
    let line: CTLine
    let descent: CGFloat
    let width, height: Int
    let size: CGSize
  }

  let attributes: [NSAttributedString.Key: Any]
  let ellipsis: CTLine
  init(font: CTFont) {
    let attributes: [NSAttributedString.Key: Any] = [
      NSAttributedString.Key(kCTFontAttributeName as String): font,
      NSAttributedString.Key(kCTForegroundColorAttributeName as String): CGColor(gray: 1, alpha: 1),
    ]
    self.attributes = attributes
    ellipsis = CTLineCreateWithAttributedString(
      NSAttributedString(string: "…", attributes: attributes) as CFAttributedString)
  }

  func measure(_ text: String, scale: CGFloat) -> Measurement {
    let source = NSAttributedString(string: String(text.prefix(160)), attributes: attributes)
    let full = CTLineCreateWithAttributedString(source as CFAttributedString)
    let line = CTLineCreateTruncatedLine(full, 232, .end, ellipsis) ?? full
    var ascent: CGFloat = 0
    var descent: CGFloat = 0
    let width = CTLineGetTypographicBounds(line, &ascent, &descent, nil)
    let w = max(1, Int(ceil((CGFloat(width) + 6) * scale)))
    let h = max(1, Int(ceil((ascent + descent + 6) * scale)))
    return Measurement(
      line: line, descent: descent, width: w, height: h,
      size: CGSize(width: CGFloat(w) / scale, height: CGFloat(h) / scale))
  }

  func pixels(_ measured: Measurement, scale: CGFloat) -> [UInt8]? {
    let w = measured.width
    let h = measured.height
    var mask = [UInt8](repeating: 0, count: w * h)
    let painted = mask.withUnsafeMutableBytes { bytes -> Bool in
      guard
        let ctx = CGContext(
          data: bytes.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w,
          space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
      else { return false }
      ctx.scaleBy(x: scale, y: scale)
      ctx.textPosition = CGPoint(x: 3, y: 3 + measured.descent)
      CTLineDraw(measured.line, ctx)
      return true
    }
    guard painted else { return nil }
    let side = vImagePixelCount(2 * min(2, max(1, Int(scale))) + 1)
    var outline = [UInt8](repeating: 0, count: mask.count)
    let status = mask.withUnsafeMutableBytes { ink in
      outline.withUnsafeMutableBytes { edge in
        var source = vImage_Buffer(
          data: ink.baseAddress!, height: vImagePixelCount(h), width: vImagePixelCount(w),
          rowBytes: w)
        var destination = vImage_Buffer(
          data: edge.baseAddress!, height: vImagePixelCount(h), width: vImagePixelCount(w),
          rowBytes: w)
        return vImageMax_Planar8(
          &source, &destination, nil, 0, 0, side, side, vImage_Flags(kvImageDoNotTile))
      }
    }
    guard status == kvImageNoError else { return nil }
    var pixels = [UInt8](repeating: 0, count: mask.count * 2)
    for index in mask.indices {
      pixels[2 * index] = mask[index]
      pixels[2 * index + 1] = outline[index]
    }
    return pixels
  }
}
