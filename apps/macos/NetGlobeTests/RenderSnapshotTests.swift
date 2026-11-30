import AppKit
import ImageIO
import MetalKit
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

  @MainActor
  private func surface() throws -> GlobeSurface {
    guard let gpu = MTLCreateSystemDefaultDevice() else {
      throw XCTSkip("Metal device unavailable")
    }
    let surface = GlobeSurface(frame: .zero, device: gpu)
    surface.isPaused = true
    XCTAssertNil(surface.failure)
    return surface
  }

  @MainActor
  func testRealMetalRenderingProducesAnImage() throws {
    let renderer = try surface()
    renderer.update(
      frame: fixture(stress: false), selection: nil, hidden: [], focused: nil, search: "",
      stars: false,
      paused: true, reduced: true, autoRotate: false, alternate: false, reset: 1, home: nil)
    let image = try renderer.renderSnapshot(blend: 0, time: 0)
    let values = try pixels(image)
    XCTAssertGreaterThan(Set(values).count, 32)
  }

  @MainActor
  func testRenderReferenceScenes() throws {
    #if arch(arm64)
      let renderer = try surface()
      let scenes: [(String, Float, String, Bool, Bool, Bool, Bool)] = [
        ("globe-high", 0, "high", false, false, false, false),
        ("globe-low", 0, "low", false, false, false, false),
        ("stars", 1, "high", false, false, false, false),
        ("transition", 0.5, "high", false, false, false, false),
        ("accessible-palette", 0, "high", true, false, false, false),
        ("reduced-motion", 0, "high", false, true, false, false),
        ("increased-contrast", 0, "high", false, false, true, false),
        ("stress-5k", 0, "high", false, false, false, true),
      ]
      let expected = testDir.appendingPathComponent("Snapshots")
      let capture = FileManager.default.fileExists(
        atPath: build.appendingPathComponent("record-render-snapshots").path)
      let output = build.appendingPathComponent("snapshots")
      if capture {
        try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
      } else if !FileManager.default.fileExists(atPath: expected.path) {
        throw XCTSkip(
          "Reference images await capture and manual review on the macOS 26 arm64 runner.")
      }
      for (name, blend, quality, alternate, reduced, contrast, stress) in scenes {
        renderer.update(
          frame: fixture(stress: stress), selection: nil, hidden: [], focused: nil, search: "",
          stars: blend == 1,
          paused: true, reduced: reduced, autoRotate: false, alternate: alternate, reset: 1,
          home: nil, quality: quality, contrast: contrast)
        let image = try renderer.renderSnapshot(blend: blend, time: reduced ? 0 : 1.25)
        let png = try XCTUnwrap(
          NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]))
        if capture {
          try png.write(to: output.appendingPathComponent(name + ".png"), options: .atomic)
        } else {
          let url = expected.appendingPathComponent(name + ".png")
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
