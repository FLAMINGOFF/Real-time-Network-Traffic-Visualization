import Metal
import MetalPerformanceShaders

@MainActor final class GlobePostProcessing {
  private let device: MTLDevice
  private let extract: MTLComputePipelineState
  private let composite: MTLRenderPipelineState
  private let blurs: [Int: MPSImageGaussianBlur]
  private var scene: MTLTexture?
  private var multisampled: MTLTexture?
  private var depth: MTLTexture?
  private var layers: [(bright: MTLTexture, blurred: MTLTexture, radius: Int)] = []
  private var previousSize = SIMD4<Int>.zero

  #if DEBUG
    var benchmarkAllocation: (samples: Int, bloomLayers: Int)? {
      guard let target = multisampled ?? scene else { return nil }
      return (target.sampleCount, layers.count)
    }
  #endif

  init(device: MTLDevice, library: MTLLibrary) throws {
    self.device = device
    guard let function = library.makeFunction(name: "extractHighlights") else {
      throw Failure.shaders
    }
    extract = try device.makeComputePipelineState(function: function)
    let p = MTLRenderPipelineDescriptor()
    p.vertexFunction = library.makeFunction(name: "skyVertex")
    p.fragmentFunction = library.makeFunction(name: "compositeGlobe")
    p.colorAttachments[0].pixelFormat = .bgra8Unorm_srgb
    composite = try device.makeRenderPipelineState(descriptor: p)
    var available: [Int: MPSImageGaussianBlur] = [:]
    if MPSSupportsMTLDevice(device) {
      for radius in [2, 4, 6] {
        let blur = MPSImageGaussianBlur(device: device, sigma: Float(radius))
        blur.edgeMode = .clamp
        available[radius] = blur
      }
    }
    blurs = available
  }
  private enum Failure: Error { case shaders }

  private func texture(
    _ format: MTLPixelFormat, _ width: Int, _ height: Int, _ samples: Int,
    usage: MTLTextureUsage
  ) -> MTLTexture? {
    let desc = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: format, width: max(1, width), height: max(1, height), mipmapped: false)
    if samples > 1 {
      desc.textureType = .type2DMultisample
      desc.sampleCount = samples
    }
    desc.usage = usage
    // Only the resolved HDR target survives the scene pass on tile-based Apple GPUs.
    desc.storageMode =
      usage == .renderTarget && device.supportsFamily(.apple1) ? .memoryless : .private
    return device.makeTexture(descriptor: desc)
  }

  func begin(width: Int, height: Int, samples: Int, bloomLevels: Int) -> MTLRenderPassDescriptor? {
    let levels = blurs.isEmpty ? 0 : bloomLevels
    let key = SIMD4(width, height, samples, levels)
    if previousSize != key {
      guard let hdr = texture(.rgba16Float, width, height, 1, usage: [.renderTarget, .shaderRead]),
        let z = texture(.depth32Float, width, height, samples, usage: .renderTarget)
      else { return nil }
      let msaa =
        samples > 1 ? texture(.rgba16Float, width, height, samples, usage: .renderTarget) : nil
      if samples > 1 && msaa == nil { return nil }
      var newLayers: [(MTLTexture, MTLTexture, Int)] = []
      let specs: [(Int, Int)] = levels == 2 ? [(2, 2), (4, 6)] : (levels == 1 ? [(4, 4)] : [])
      for (scale, radius) in specs {
        guard
          let a = texture(
            .rgba16Float, width / scale, height / scale, 1, usage: [.shaderRead, .shaderWrite]),
          let b = texture(
            .rgba16Float, width / scale, height / scale, 1, usage: [.shaderRead, .shaderWrite])
        else { return nil }
        newLayers.append((a, b, radius))
      }
      scene = hdr
      depth = z
      multisampled = msaa
      layers = newLayers
      previousSize = key
    }
    let pass = MTLRenderPassDescriptor()
    let target = pass.colorAttachments[0]!
    target.texture = multisampled ?? scene
    target.loadAction = .dontCare
    target.storeAction = samples > 1 ? .multisampleResolve : .store
    if samples > 1 { target.resolveTexture = scene }
    pass.depthAttachment.texture = depth
    pass.depthAttachment.loadAction = .clear
    pass.depthAttachment.clearDepth = 1
    pass.depthAttachment.storeAction = .dontCare
    return pass
  }

  func compositeScene(_ command: MTLCommandBuffer, target: MTLTexture) -> MTLRenderCommandEncoder? {
    guard let scene else { return nil }
    for layer in layers {
      guard let kernel = command.makeComputeCommandEncoder(), let blur = blurs[layer.radius] else {
        return nil
      }
      kernel.setComputePipelineState(extract)
      kernel.setTexture(scene, index: 0)
      kernel.setTexture(layer.bright, index: 1)
      let size = MTLSize(width: 8, height: 8, depth: 1)
      let count = MTLSize(
        width: (layer.bright.width + 7) / 8, height: (layer.bright.height + 7) / 8, depth: 1)
      kernel.dispatchThreadgroups(count, threadsPerThreadgroup: size)
      kernel.endEncoding()
      blur.encode(
        commandBuffer: command, sourceTexture: layer.bright, destinationTexture: layer.blurred)
    }
    let pass = MTLRenderPassDescriptor()
    pass.colorAttachments[0].texture = target
    pass.colorAttachments[0].loadAction = .dontCare
    pass.colorAttachments[0].storeAction = .store
    guard let encoder = command.makeRenderCommandEncoder(descriptor: pass) else { return nil }
    encoder.setRenderPipelineState(composite)
    encoder.setFragmentTexture(scene, index: 0)
    encoder.setFragmentTexture(layers.first?.blurred ?? scene, index: 1)
    encoder.setFragmentTexture(layers.last?.blurred ?? scene, index: 2)
    var count = UInt32(layers.count)
    encoder.setFragmentBytes(&count, length: 4, index: 0)
    encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
    return encoder
  }
}
