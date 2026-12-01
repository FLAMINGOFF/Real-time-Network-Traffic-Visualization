import Metal
import MetalPerformanceShaders

@MainActor final class GlobePostProcessing {
  private typealias Filter = (scale: Int, blur: MPSImageGaussianBlur)
  private typealias Layer = (bright: MTLTexture, blurred: MTLTexture, blur: MPSImageGaussianBlur)

  private let device: MTLDevice
  private let extract: MTLComputePipelineState
  private let extractPair: MTLComputePipelineState?
  private let composite: MTLRenderPipelineState
  private let highFilters: [Filter]
  private let singleFilter: [Filter]
  private var scene: MTLTexture?
  private var multisampled: MTLTexture?
  private var depth: MTLTexture?
  private var layers: [Layer] = []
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
    if MPSSupportsMTLDevice(device) {
      func filter(scale: Int, sigma: Float) -> Filter {
        let blur = MPSImageGaussianBlur(device: device, sigma: sigma)
        blur.edgeMode = .clamp
        return (scale, blur)
      }
      extractPair = library.makeFunction(name: "extractBloomPyramid").flatMap {
        try? device.makeComputePipelineState(function: $0)
      }
      if extractPair != nil {
        // Match the original blur footprint in screen pixels after the 2×2 average
        // and the final bilinear upsample.
        highFilters = [filter(scale: 4, sigma: 0.9014), filter(scale: 8, sigma: 2.9686)]
      } else {
        highFilters = [filter(scale: 2, sigma: 2), filter(scale: 4, sigma: 6)]
      }
      singleFilter = [filter(scale: 4, sigma: 4)]
    } else {
      extractPair = nil
      highFilters = []
      singleFilter = []
    }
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
    let levels = highFilters.isEmpty ? 0 : bloomLevels
    let key = SIMD4(width, height, samples, levels)
    if previousSize != key {
      guard let hdr = texture(.rgba16Float, width, height, 1, usage: [.renderTarget, .shaderRead]),
        let z = texture(.depth32Float, width, height, samples, usage: .renderTarget)
      else { return nil }
      let msaa =
        samples > 1 ? texture(.rgba16Float, width, height, samples, usage: .renderTarget) : nil
      if samples > 1 && msaa == nil { return nil }
      var newLayers: [Layer] = []
      let filters = levels == 2 ? highFilters : (levels == 1 ? singleFilter : [])
      for (scale, blur) in filters {
        guard
          let a = texture(
            .rgba16Float, width / scale, height / scale, 1, usage: [.shaderRead, .shaderWrite]),
          let b = texture(
            .rgba16Float, width / scale, height / scale, 1, usage: [.shaderRead, .shaderWrite])
        else { return nil }
        newLayers.append((a, b, blur))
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
    if let narrow = layers.first?.bright {
      guard let kernel = command.makeComputeCommandEncoder() else { return nil }
      kernel.setTexture(scene, index: 0)
      func dispatch(width: Int, height: Int) {
        let group = MTLSize(width: 8, height: 8, depth: 1)
        let count = MTLSize(width: (width + 7) / 8, height: (height + 7) / 8, depth: 1)
        kernel.dispatchThreadgroups(count, threadsPerThreadgroup: group)
      }
      if layers.count == 2, let extractPair {
        kernel.setComputePipelineState(extractPair)
        kernel.setTexture(narrow, index: 1)
        kernel.setTexture(layers[1].bright, index: 2)
        // Each thread writes up to 2×2 narrow pixels and one wide pixel.
        dispatch(width: (narrow.width + 1) / 2, height: (narrow.height + 1) / 2)
      } else {
        kernel.setComputePipelineState(extract)
        for layer in layers {
          kernel.setTexture(layer.bright, index: 1)
          dispatch(width: layer.bright.width, height: layer.bright.height)
        }
      }
      kernel.endEncoding()
    }
    for layer in layers {
      layer.blur.encode(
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
