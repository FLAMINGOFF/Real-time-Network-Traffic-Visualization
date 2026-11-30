import AppKit
import CoreText
import Metal
import simd

private struct TextQuad {
  var bounds, atlas: SIMD4<Float>
}

@MainActor final class GlobeLabels {
  private struct Label {
    let size: CGSize
    let atlas: SIMD4<Float>
  }
  private let pipeline: MTLRenderPipelineState
  private let device: MTLDevice
  private var texture: MTLTexture?
  private var cache: [String: Label] = [:]
  private let dimension = 2048
  private var x = 0, y = 0, rowHeight = 0
  private var scale: CGFloat = 0
  private var previous: [Selection: Int] = [:]
  func resetPlacement() { previous.removeAll(keepingCapacity: true) }

  init(device: MTLDevice, library: MTLLibrary) throws {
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
    pipeline = try device.makeRenderPipelineState(descriptor: desc)
  }
  private func reset(_ scale: CGFloat) -> Bool {
    let desc = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: .rg8Unorm, width: dimension, height: dimension, mipmapped: false)
    desc.storageMode = device.supportsFamily(.apple1) ? .shared : .managed
    desc.usage = .shaderRead
    guard let replacement = device.makeTexture(descriptor: desc) else { return false }
    self.scale = scale
    texture = replacement
    cache = [:]
    x = 0
    y = 0
    rowHeight = 0
    return true
  }

  private func glyphs(_ text: String) -> Label? {
    if let saved = cache[text] { return saved }
    let font = NSFont.systemFont(ofSize: 11, weight: .medium)
    let attributes: [NSAttributedString.Key: Any] = [
      NSAttributedString.Key(kCTFontAttributeName as String): font as CTFont,
      NSAttributedString.Key(kCTForegroundColorAttributeName as String): CGColor(gray: 1, alpha: 1),
    ]
    let source = NSAttributedString(string: String(text.prefix(160)), attributes: attributes)
    let full = CTLineCreateWithAttributedString(source as CFAttributedString)
    let ellipsis = CTLineCreateWithAttributedString(
      NSAttributedString(string: "…", attributes: attributes) as CFAttributedString)
    let line = CTLineCreateTruncatedLine(full, 232, .end, ellipsis) ?? full
    var ascent: CGFloat = 0
    var descent: CGFloat = 0
    let width = CTLineGetTypographicBounds(line, &ascent, &descent, nil)
    let w = max(1, Int(ceil((CGFloat(width) + 6) * scale)))
    let h = max(1, Int(ceil((ascent + descent + 6) * scale)))
    guard w < dimension && h < dimension, let texture else { return nil }
    if x + w + 1 > dimension {
      x = 0
      y += rowHeight + 1
      rowHeight = 0
    }
    // Rebuild on the next frame so quads already placed this frame keep their atlas.
    guard y + h + 1 <= dimension else { return nil }
    var mask = [UInt8](repeating: 0, count: w * h)
    let painted = mask.withUnsafeMutableBytes { bytes -> Bool in
      guard
        let ctx = CGContext(
          data: bytes.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w,
          space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
      else { return false }
      ctx.scaleBy(x: scale, y: scale)
      ctx.textPosition = CGPoint(x: 3, y: 3 + descent)
      CTLineDraw(line, ctx)
      return true
    }
    guard painted else { return nil }
    var pixels = [UInt8](repeating: 0, count: w * h * 2)
    let radius = min(2, max(1, Int(scale)))
    for yy in 0..<h {
      for xx in 0..<w {
        let offset = yy * w + xx
        pixels[offset * 2] = mask[offset]
        var outline: UInt8 = 0
        for ry in max(0, yy - radius)...min(h - 1, yy + radius) {
          for rx in max(0, xx - radius)...min(w - 1, xx + radius) {
            outline = max(outline, mask[ry * w + rx])
          }
        }
        pixels[offset * 2 + 1] = outline
      }
    }
    pixels.withUnsafeBytes {
      if let ptr = $0.baseAddress {
        texture.replace(
          region: MTLRegionMake2D(x, y, w, h), mipmapLevel: 0, withBytes: ptr, bytesPerRow: w * 2)
      }
    }
    let div = Float(dimension)
    let entry = Label(
      size: CGSize(width: CGFloat(w) / scale, height: CGFloat(h) / scale),
      atlas: SIMD4(Float(x) / div, Float(y) / div, Float(w) / div, Float(h) / div))
    cache[text] = entry
    x += w + 1
    rowHeight = max(rowHeight, h)
    return entry
  }

  func draw(
    command: MTLCommandBuffer, target: MTLTexture, scene: SceneGeometry, camera: OrbitCamera,
    stars: Bool, scale: CGFloat, limit: Int, selected: Selection?, hovered: Selection?,
    enabled: Bool
  ) {
    let labels = AppSignposts.render.beginInterval(
      "labels", id: AppSignposts.render.makeSignpostID())
    defer { AppSignposts.render.endInterval("labels", labels) }
    if self.scale != scale || y + rowHeight + 64 >= dimension || texture == nil {
      guard reset(scale) else { return }
    }
    let bounds = CGRect(
      x: 0, y: 0, width: CGFloat(target.width) / scale, height: CGFloat(target.height) / scale)
    let interior = bounds.insetBy(dx: 8, dy: 8)
    var occupied: [CGRect] = []
    var placed: [Selection: Int] = [:]
    var quads: [TextQuad] = []
    let candidates = scene.labelTargets
    let important = candidates.filter { $0.selection == selected || $0.selection == hovered }
    let others = enabled ? candidates : []
    for t in important + others where t.star == stars && placed[t.selection] == nil {
      if quads.count >= limit + important.count { break }
      guard let p = camera.project(t.position, rect: bounds, star: stars), interior.contains(p),
        let label = glyphs(t.label)
      else { continue }
      let w = label.size.width
      let h = label.size.height
      let offsets = [
        CGPoint(x: 8, y: -h / 2), CGPoint(x: -w - 8, y: -h / 2), CGPoint(x: -w / 2, y: 8),
        CGPoint(x: -w / 2, y: -h - 8),
      ]
      let order =
        previous[t.selection].map { first in [first] + [0, 1, 2, 3].filter { $0 != first } } ?? [
          0, 1, 2, 3,
        ]
      for i in order {
        let box = CGRect(
          origin: CGPoint(x: p.x + offsets[i].x, y: p.y + offsets[i].y), size: label.size)
        guard interior.contains(box), !occupied.contains(where: { $0.intersects(box) }) else {
          continue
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
    previous = placed
    guard !quads.isEmpty, let texture else { return }
    let pass = MTLRenderPassDescriptor()
    pass.colorAttachments[0].texture = target
    pass.colorAttachments[0].loadAction = .load
    pass.colorAttachments[0].storeAction = .store
    guard let encoder = command.makeRenderCommandEncoder(descriptor: pass) else { return }
    encoder.setRenderPipelineState(pipeline)
    encoder.setFragmentTexture(texture, index: 0)
    quads.withUnsafeBytes { bytes in
      guard let p = bytes.baseAddress else { return }
      encoder.setVertexBytes(p, length: bytes.count, index: 0)
    }
    encoder.drawPrimitives(
      type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: quads.count)
    encoder.endEncoding()
  }
}
