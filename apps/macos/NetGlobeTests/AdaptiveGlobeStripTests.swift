import Metal
import XCTest

@testable import NetGlobe

final class AdaptiveGlobeStripTests: XCTestCase {
  func testIndirectStripKeepsAllRoutesAndReversesEntirePainterOrder() throws {
    guard let device = MTLCreateSystemDefaultDevice() else { throw XCTSkip("Metal unavailable") }
    let library = try XCTUnwrap(device.makeDefaultLibrary())
    let queue = try XCTUnwrap(device.makeCommandQueue())
    func words(_ count: Int) throws -> MTLBuffer {
      try XCTUnwrap(device.makeBuffer(length: count * 4, options: .storageModeShared))
    }
    // Cross a 64-route scan group. Alternate fully retained and coalesced curves in route order.
    let masks: [UInt32] = [15, 8, 10]
    let routeCount = 67
    let routes = (0..<routeCount).map {
      RenderRoute(start: .zero, end: .zero, color: .zero, rates: SIMD4(0, 0, Float($0 % 3), 0))
    }
    let strokes = try XCTUnwrap(
      device.makeBuffer(bytes: routes, length: routes.count * MemoryLayout<RenderRoute>.stride))
    let curveMasks = masks.flatMap { Array(repeating: $0, count: 16) }
    let maps = try XCTUnwrap(device.makeBuffer(bytes: curveMasks, length: curveMasks.count * 4))
    let offsets = try words(routeCount)
    let blocks = try words(2)
    let indices = try words(routeCount * 132)
    let arguments = try words(5)
    var expected: [UInt32] = []
    for route in 0..<routeCount {
      let base = UInt32(route << 8)
      expected.append(contentsOf: [base, base + 1])
      for step in 1...64 where masks[route % 3] & (1 << ((step - 1) % 4)) != 0 {
        let vertex = base + UInt32(2 * step)
        expected.append(contentsOf: [vertex, vertex + 1])
      }
      expected.append(base + 129)
      expected.append(route + 1 == routeCount ? base + 129 : base + 256)
    }
    for reverse: UInt32 in [0, 1] {
      let command = try XCTUnwrap(queue.makeCommandBuffer())
      func dispatch(
        _ name: String, groups: Int, width: Int, bindings: (MTLComputeCommandEncoder) -> Void
      ) throws {
        let function = try XCTUnwrap(library.makeFunction(name: name))
        let pipeline = try device.makeComputePipelineState(function: function)
        let encoder = try XCTUnwrap(command.makeComputeCommandEncoder())
        encoder.setComputePipelineState(pipeline)
        bindings(encoder)
        encoder.dispatchThreadgroups(
          MTLSize(width: groups, height: 1, depth: 1),
          threadsPerThreadgroup: MTLSize(width: width, height: 1, depth: 1))
        encoder.endEncoding()
      }
      var count = UInt32(routeCount)
      var groupCount: UInt32 = 2
      var direction = reverse
      try dispatch("countAdaptive", groups: 2, width: 64) { encoder in
        for (slot, buffer) in [strokes, maps, offsets, blocks].enumerated() {
          encoder.setBuffer(buffer, offset: 0, index: slot)
        }
        encoder.setBytes(&count, length: 4, index: 4)
      }
      try dispatch("sumAdaptive", groups: 1, width: 1) { encoder in
        encoder.setBuffer(blocks, offset: 0, index: 0)
        encoder.setBuffer(arguments, offset: 0, index: 1)
        encoder.setBytes(&groupCount, length: 4, index: 2)
      }
      try dispatch("emitAdaptive", groups: 3, width: 32) { encoder in
        for (slot, buffer) in [strokes, maps, offsets, blocks, indices].enumerated() {
          encoder.setBuffer(buffer, offset: 0, index: slot)
        }
        encoder.setBytes(&count, length: 4, index: 5)
        encoder.setBuffer(arguments, offset: 0, index: 6)
        encoder.setBytes(&direction, length: 4, index: 7)
      }
      command.commit()
      command.waitUntilCompleted()
      XCTAssertEqual(command.status, .completed)
      let args = UnsafeBufferPointer(
        start: arguments.contents().assumingMemoryBound(to: UInt32.self), count: 5)
      XCTAssertEqual(Array(args), [UInt32(expected.count), 1, 0, 0, 0])
      let actual = UnsafeBufferPointer(
        start: indices.contents().assumingMemoryBound(to: UInt32.self), count: expected.count)
      XCTAssertTrue(actual.elementsEqual(reverse == 0 ? expected : Array(expected.reversed())))
    }
  }
}
