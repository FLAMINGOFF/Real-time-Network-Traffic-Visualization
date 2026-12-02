import AppKit
import MetalKit

enum Original {}

struct AuditError: Error, CustomStringConvertible {
  let description: String
}

@MainActor protocol AuditSurface: AnyObject {
  func prepareAudit(_ frame: TrafficFrame, yaw: Float, zoom: Float, starZoom: Float) throws
  func auditPixels(blend: Float, time: Float) throws -> Data
}

let auditSize = CGSize(width: 1600, height: 1000)

@MainActor func auditReadback(
  device: MTLDevice, command: MTLCommandBuffer, draw: (MTLTexture) -> Bool
) throws -> Data {
  let width = Int(auditSize.width)
  let height = Int(auditSize.height)
  let length = width * height * 4
  let descriptor = MTLTextureDescriptor.texture2DDescriptor(
    pixelFormat: .bgra8Unorm_srgb, width: width, height: height, mipmapped: false)
  descriptor.storageMode = .private
  descriptor.usage = [.renderTarget]
  let mode: MTLResourceOptions = device.hasUnifiedMemory ? .storageModeShared : .storageModeManaged
  guard let target = device.makeTexture(descriptor: descriptor),
    let buffer = device.makeBuffer(length: length, options: mode), draw(target),
    let blit = command.makeBlitCommandEncoder()
  else { throw AuditError(description: "Image readback or scene encoding failed") }
  blit.copy(
    from: target, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
    sourceSize: MTLSize(width: width, height: height, depth: 1), to: buffer, destinationOffset: 0,
    destinationBytesPerRow: width * 4, destinationBytesPerImage: length)
  if buffer.storageMode == .managed { blit.synchronize(resource: buffer) }
  blit.endEncoding()
  command.commit()
  command.waitUntilCompleted()
  if let error = command.error { throw error }
  return Data(bytes: buffer.contents(), count: length)
}

@main enum RenderImageAudit {
  struct Case: Codable {
    let yaw, globeZoom, starZoom, time, blend: Float
    let direction, sweep: String
    let outlierFraction, meanAbsoluteError: Double
  }

  struct Report: Codable {
    let device: String
    let frameSequence: UInt64
    let activeFlows, routes, places, starLinks: Int
    let cases: [Case]
  }

  static func difference(_ a: Data, _ b: Data) throws -> (outliers: Double, mean: Double) {
    guard a.count == 1600 * 1000 * 4, b.count == a.count else {
      throw AuditError(description: "Expected two 1600×1000 BGRA8 images")
    }
    var outliers = 0
    var total = 0
    a.withUnsafeBytes { first in
      b.withUnsafeBytes { second in
        let original = first.bindMemory(to: UInt8.self)
        let candidate = second.bindMemory(to: UInt8.self)
        for p in stride(from: 0, to: a.count, by: 4) {
          var largest = 0
          for channel in p..<(p + 4) {
            let delta = abs(Int(original[channel]) - Int(candidate[channel]))
            largest = max(largest, delta)
            total += delta
          }
          if largest > 2 { outliers += 1 }
        }
      }
    }
    return (Double(outliers) / Double(a.count / 4), Double(total) / Double(a.count))
  }

  static func snapshot(in directory: URL) async throws -> TrafficFrame {
    let engine = EngineClient()
    try await engine.open(.demo("stress-5k"), dataDirectory: directory)
    for _ in 0..<600 {
      if let frame = await engine.frame(after: 0), frame.active == 100_000,
        frame.routes.count == 5000, frame.places.count == 2000, frame.links.count == 3000
      {
        await engine.close()
        return frame
      }
      try await Task.sleep(for: .milliseconds(100))
    }
    await engine.close()
    throw AuditError(description: "Timed out waiting for the complete Rust stress scene")
  }

  static func directionFrame(_ frame: TrafficFrame, direction: String) -> TrafficFrame {
    if direction == "native" { return frame }
    var copy = frame
    copy.routes = frame.routes.map { route in
      let rate = route.up + route.down
      return Route(
        id: route.id, app: route.app, place: route.place, up: direction == "upload" ? rate : 0,
        down: direction == "download" ? rate : 0, flows: route.flows, risk: route.risk)
    }
    return copy
  }

  @MainActor static func run(in directory: URL) async throws {
    _ = NSApplication.shared
    guard let device = MTLCreateSystemDefaultDevice() else {
      throw AuditError(description: "A Metal device is required")
    }
    let data = directory.appendingPathComponent("synthetic", isDirectory: true)
    try FileManager.default.createDirectory(at: data, withIntermediateDirectories: true)
    let frame = try await snapshot(in: data)
    let bounds = CGRect(x: 0, y: 0, width: 800, height: 500)
    let times: [Float] = [0, 0.13, 0.639, 1.91, 7.32, 12, 34.419]
    let blends: [Float] = [0, 0.025, 0.12, 0.25, 0.40, 0.475, 0.5, 0.75, 1]
    let cameras: [(Float, Float, Float)] = [
      (0, 4.3, 5), (35, 4.3, 5), (-0.001, 4.3, 5), (0, 1.7, 5), (0, 3.6, 5),
      (0, 5.2, 5), (0, 7, 5), (0, 4.3, 1.25),
    ]
    var cases = [Case]()
    for (index, camera) in cameras.enumerated() {
      let (yaw, globe, stars) = camera
      for direction in index == 0 ? ["native", "upload", "download"] : ["native"] {
        let candidate = GlobeSurface(frame: bounds, device: device)
        // The production surface creates its Metal pipelines asynchronously.
        await candidate.waitForRenderer()
        try autoreleasepool {
          let input = directionFrame(frame, direction: direction)
          let original = Original.GlobeSurface(frame: bounds, device: device)
          try original.prepareAudit(input, yaw: yaw, zoom: globe, starZoom: stars)
          try candidate.prepareAudit(input, yaw: yaw, zoom: globe, starZoom: stars)
          for (i, time) in (index == 0 ? times : [0.639, 12]).enumerated() {
            let forward = i.isMultiple(of: 2)
            let weights: [Float] = index == 0 ? blends : [0, 0.25, 0.4]
            for blend in forward ? weights : Array(weights.reversed()) {
              try autoreleasepool {
                let reference = try original.auditPixels(blend: blend, time: time)
                let actual = try candidate.auditPixels(blend: blend, time: time)
                let error = try difference(reference, actual)
                cases.append(
                  Case(
                    yaw: yaw, globeZoom: globe, starZoom: stars, time: time, blend: blend,
                    direction: direction, sweep: forward ? "forward" : "reverse",
                    outlierFraction: error.outliers, meanAbsoluteError: error.mean))
              }
            }
          }
        }
      }
    }
    let report = Report(
      device: device.name, frameSequence: frame.sequence, activeFlows: frame.active,
      routes: frame.routes.count, places: frame.places.count, starLinks: frame.links.count,
      cases: cases)
    try JSONEncoder().encode(report).write(to: directory.appendingPathComponent("cases.json"))
  }

  @MainActor static func main() async {
    do {
      try await run(in: URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true))
    } catch {
      FileHandle.standardError.write(Data((String(describing: error) + "\n").utf8))
      exit(1)
    }
  }
}
