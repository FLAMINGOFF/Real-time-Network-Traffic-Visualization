import SwiftUI
import simd

enum Palette {
  static let regular: [UInt32] = [
    0xC3BC5A, 0x96A136, 0xA6C56D, 0x74AA54, 0x85CC87, 0x4AB074,
    0x62D0A4, 0x02B194, 0x44D0C1, 0x00AEAE, 0x3BCDDC, 0x01AAC6,
    0x51C7F1, 0x2EA4DC, 0x71BFFF, 0x5E9AE7, 0x95B6FE, 0x8190E8,
    0xB0ADFF, 0x9E87E0, 0xC9A3F5, 0xB67ECF, 0xDE9CE2, 0xC978B8,
  ]
  static let accessible: [UInt32] = [
    0x56B4E9, 0x1DB386, 0xF0E442, 0x3C8DDB, 0xCC79A7, 0xE8E8E8,
  ]
  static func rgb(_ index: Int, accessible alternate: Bool) -> SIMD3<Float> {
    let values = alternate ? accessible : regular
    return components(values[index % values.count])
  }
  static func components(_ value: UInt32) -> SIMD3<Float> {
    return SIMD3(Float((value >> 16) & 255), Float((value >> 8) & 255), Float(value & 255)) / 255
  }
  static func linear(_ c: SIMD3<Float>) -> SIMD3<Float> {
    func channel(_ x: Float) -> Float { x <= 0.04045 ? x / 12.92 : pow((x + 0.055) / 1.055, 2.4) }
    return SIMD3(channel(c.x), channel(c.y), channel(c.z))
  }
  static func color(_ index: Int, accessible: Bool, override custom: UInt32? = nil) -> Color {
    let c = custom.map(components) ?? rgb(index, accessible: accessible)
    return Color(red: Double(c.x), green: Double(c.y), blue: Double(c.z))
  }
}

struct RenderRoute {
  var start, end, color, rates: SIMD4<Float>
  var anchorStart = SIMD4<Float>.zero
  var anchorEnd = SIMD4<Float>.zero
}
// Layouts shared with Globe.metal. The stroke array follows the public route draw order.
struct GlobeMaterialStroke {
  let width: Float
  let curve: UInt32
  let row: UInt32
}
struct GlobeMaterial: Hashable {
  let color: SIMD4<Float>
  let directions: UInt32
}
struct GlobeCurve: Equatable {
  var start = SIMD4<Float>.zero
  var tangent = SIMD4<Float>.zero
  var endRadius = SIMD4<Float>.zero
}
struct RenderNode {
  var position, color, style: SIMD4<Float>
  var anchor = SIMD4<Float>.zero
}
struct PickTarget {
  var position: SIMD3<Float>
  var selection: Selection
  var label: String
  var star: Bool
  var coordinate: Coordinate?
  var rate: Float = 0
  var risk: Int = 0
}
struct PickArc {
  var start, end: SIMD3<Float>
  var selection: Selection
  var label: String
}

struct SceneGeometry {
  static let denseRouteThreshold = 2_500
  private static let maximumMaterialRows = 256
  private(set) var materialStrokes: [GlobeMaterialStroke] = []
  private(set) var globeMaterials: [GlobeMaterial] = []
  private(set) var globeTailEstimate: SIMD4<Float>?
  var routes: [RenderRoute] = []
  private(set) var globeAlphaFloor: Float = 1
  private(set) var linkAlphaFloor: Float = 1
  var globeRouteCount = 0
  var globeCurves: [GlobeCurve] = []
  var nodes: [RenderNode] = []
  var globeNodeCount = 0
  var targets: [PickTarget] = []
  var labelTargets: [PickTarget] = []
  var arcs: [PickArc] = []

  init(
    frame: TrafficFrame, hidden: Set<UInt32>, focused: UInt32?, selection: Selection?,
    alternate: Bool, search: String, homeOverride: Coordinate?
  ) {
    guard frame.sequence > 0 else { return }
    routes.reserveCapacity(frame.routes.count + frame.links.count)
    nodes.reserveCapacity(1 + frame.places.count + frame.apps.count + frame.stars.count)
    targets.reserveCapacity(frame.places.count + frame.apps.count + frame.stars.count)
    arcs.reserveCapacity(frame.routes.count)
    struct AppStyle {
      let name: String
      let star: SIMD3<Float>
      let baseColor: SIMD3<Float>
      let focused: Bool
      let matchesSearch: Bool
    }
    let apps = Dictionary(
      uniqueKeysWithValues: frame.apps.lazy.filter { !hidden.contains($0.id) }.map { app in
        let rgb =
          app.customColor.map(Palette.components) ?? Palette.rgb(app.color, accessible: alternate)
        let style = AppStyle(
          name: app.name, star: app.star, baseColor: Palette.linear(rgb),
          focused: focused == nil || focused == app.id,
          matchesSearch: search.isEmpty || app.name.localizedCaseInsensitiveContains(search))
        return (app.id, style)
      })
    // Traffic ranking can reorder unchanged places at every tick. Give their curves
    // stable GPU slots while keeping the producer's route and node painter order.
    let byID = frame.places.indices.sorted { frame.places[$0].id < frame.places[$1].id }
    let places = Dictionary(
      uniqueKeysWithValues: byID.enumerated().map { slot, index in
        (frame.places[index].id, (index: index, slot: slot))
      })
    let stars = Dictionary(
      uniqueKeysWithValues: frame.stars.indices.lazy.map { (frame.stars[$0].id, $0) })
    let home = (homeOverride ?? frame.home).sphere * 1.003
    let homeLength = simd_length(home)
    let homeDirection = home / homeLength
    struct ArcEnd {
      let position: SIMD3<Float>
      let nodePosition: SIMD3<Float>
      let basis: SIMD4<Float>
    }
    globeCurves = Array(repeating: GlobeCurve(), count: frame.places.count)
    var arcEnds = [ArcEnd?](repeating: nil, count: frame.places.count)
    var starAnchors = [SIMD3<Float>?](repeating: nil, count: frame.stars.count)
    let highColor = Palette.linear(Palette.components(alternate ? 0xD55E00 : 0xFF4D4F))
    let warningColor = Palette.linear(Palette.components(alternate ? 0xE69F00 : 0xF5A524))
    let placeColor = Palette.linear(Palette.components(0xF2F5FA))
    func riskColor(_ risk: Int, base: SIMD3<Float>) -> SIMD3<Float> {
      if risk >= 3 { return highColor }
      if risk == 2 { return warningColor }
      return base
    }
    func color(_ app: AppStyle, _ risk: Int, _ title: String) -> SIMD4<Float> {
      let highlighted =
        app.focused && (app.matchesSearch || title.localizedCaseInsensitiveContains(search))
      return SIMD4(riskColor(risk, base: app.baseColor), highlighted ? 1 : 0.15)
    }
    func appendRoute(
      _ start: SIMD3<Float>, _ end: SIMD3<Float>, app: AppStyle, risk: Int,
      up: Float, down: Float, label: String, selected: Bool, star: Bool,
      anchor: SIMD3<Float> = .zero, arcBasis: SIMD4<Float> = .zero, curveIndex: Int = 0
    ) {
      let width = min(7, 1.1 + log10(1 + (up + down) / 1000) * 0.65) + (selected ? 2 : 0)
      let tint = color(app, risk, label)
      if star {
        linkAlphaFloor = min(linkAlphaFloor, tint.w)
      } else {
        globeAlphaFloor = min(globeAlphaFloor, tint.w)
      }
      routes.append(
        RenderRoute(
          start: SIMD4(start, width), end: SIMD4(end, Float(risk)),
          color: tint, rates: SIMD4(up, down, Float(curveIndex), star ? 1 : 0),
          anchorStart: star ? SIMD4(home, 0) : SIMD4(homeDirection, homeLength),
          anchorEnd: star ? SIMD4(anchor, 0) : arcBasis))
    }
    for route in frame.routes {
      guard let app = apps[route.app], let place = places[route.place]
      else { continue }
      let placeIndex = place.index
      let p = frame.places[placeIndex]
      let end: ArcEnd
      if let cached = arcEnds[placeIndex] {
        end = cached
      } else {
        let sphere = p.coordinate.sphere
        let position = sphere * (p.kind == 5 ? 1.25 : (p.kind == 3 ? 1.05 : 1.003))
        let radius = simd_length(position)
        let direction = position / radius
        let d = simd_clamp(simd_dot(homeDirection, direction), -1, 1)
        var tangent = direction - d * homeDirection
        if simd_length_squared(tangent) < 1e-9 {
          tangent = simd_cross(
            abs(homeDirection.y) < 0.9 ? SIMD3(0, 1, 0) : SIMD3(1, 0, 0), homeDirection)
        }
        end = ArcEnd(
          position: position,
          nodePosition: sphere * (p.kind == 5 ? 1.25 : (p.kind == 3 ? 1.05 : 1.006)),
          basis: SIMD4(simd_normalize(tangent), acos(d)))
        arcEnds[placeIndex] = end
        globeCurves[place.slot] = GlobeCurve(
          start: SIMD4(homeDirection, homeLength), tangent: end.basis,
          endRadius: SIMD4(radius, 0, 0, 0))
      }
      let position = end.position
      let label = "\(app.name) → \(p.label)"
      appendRoute(
        home, position, app: app, risk: route.risk, up: route.up, down: route.down,
        label: label, selected: selection == .route(route.id), star: false,
        arcBasis: end.basis, curveIndex: place.slot)
      arcs.append(PickArc(start: home, end: position, selection: .route(route.id), label: label))
    }
    globeRouteCount = routes.count
    prepareGlobeMaterials()
    nodes.append(
      RenderNode(
        position: SIMD4(home, 12), color: SIMD4(Palette.linear(Palette.components(0x5CE1E6)), 1),
        style: SIMD4(1, 0, 0, 0)))
    for (index, p) in frame.places.enumerated() {
      guard let pos = arcEnds[index]?.nodePosition else { continue }
      let size = min(16, 6 + log10(1 + p.up + p.down)) + (selection == .place(p.id) ? 4 : 0)
      nodes.append(
        RenderNode(
          position: SIMD4(pos, size),
          color: SIMD4(riskColor(p.risk, base: placeColor), 1),
          style: SIMD4(Float(p.kind), 0, Float(p.risk), 0)))
      targets.append(
        PickTarget(
          position: pos, selection: .place(p.id), label: p.label, star: false,
          coordinate: p.coordinate, rate: p.up + p.down, risk: p.risk))
    }
    globeNodeCount = nodes.count
    for link in frame.links {
      guard let app = apps[link.app], let starIndex = stars[link.star] else { continue }
      let star = frame.stars[starIndex]
      let anchor: SIMD3<Float>
      if let cached = starAnchors[starIndex] {
        anchor = cached
      } else {
        anchor = star.anchor.sphere * 1.002
        starAnchors[starIndex] = anchor
      }
      appendRoute(
        app.star, star.position, app: app, risk: link.risk, up: link.up, down: link.down,
        label: star.label, selected: selection == .star(star.id), star: true,
        anchor: anchor)
    }
    for a in frame.apps {
      guard let app = apps[a.id] else { continue }
      nodes.append(
        RenderNode(
          position: SIMD4(a.star, 14), color: color(app, 0, a.name), style: SIMD4(1, 1, 0, 0),
          anchor: SIMD4(home, 0)))
      targets.append(
        PickTarget(
          position: a.star, selection: .app(a.id), label: a.name, star: true, rate: a.up + a.down,
          risk: a.risk))
    }
    for (index, s) in frame.stars.enumerated() {
      guard let anchor = starAnchors[index] else { continue }
      nodes.append(
        RenderNode(
          position: SIMD4(s.position, 9), color: SIMD4(0.65, 0.84, 1, 1), style: SIMD4(0, 1, 0, 0),
          anchor: SIMD4(anchor, 0)))
      targets.append(
        PickTarget(
          position: s.position, selection: .star(s.id), label: s.label, star: true,
          rate: s.up + s.down))
    }
    labelTargets = targets.sorted {
      if $0.risk != $1.risk { return $0.risk > $1.risk }
      if $0.rate != $1.rate { return $0.rate > $1.rate }
      return $0.label < $1.label
    }
  }

  // Build from the filtered globe routes, before star links are appended. Scene construction
  // already runs on the geometry producer for live traffic ticks.
  private mutating func prepareGlobeMaterials() {
    guard globeRouteCount >= Self.denseRouteThreshold else { return }
    var rows: [GlobeMaterial: UInt32] = [:]
    var completeTable = true
    var colorSum = SIMD3<Float>.zero
    materialStrokes.reserveCapacity(globeRouteCount)
    for route in routes {
      colorSum += SIMD3(route.color.x, route.color.y, route.color.z)
      guard completeTable else { continue }
      // Match the two step(.001, rate) flags in the ribbon vertex shader.
      let directions: UInt32 =
        (route.rates.x >= 0.001 ? 1 : 0) | (route.rates.y >= 0.001 ? 2 : 0)
      let material = GlobeMaterial(color: route.color, directions: directions)
      let row: UInt32
      if let existing = rows[material] {
        row = existing
      } else {
        guard globeMaterials.count < Self.maximumMaterialRows else {
          completeTable = false
          materialStrokes.removeAll()
          globeMaterials.removeAll()
          continue
        }
        row = UInt32(globeMaterials.count)
        globeMaterials.append(material)
        rows[material] = row
      }
      materialStrokes.append(
        GlobeMaterialStroke(width: route.start.w, curve: UInt32(route.rates.z), row: row))
    }
    guard globeAlphaFloor == 1 else { return }
    let mean = colorSum / Float(globeRouteCount)
    // Approximate the unresolved layers with one premultiplied representative stroke. The
    // pulse and opacity are empirical, including for samples with exactly the cutoff count.
    let representativePulse: Float = 0.134
    let representativeOpacity: Float = 0.65
    let highlight = SIMD3<Float>(1.55, 1.82, 2)
    let color = mean * (1 - 0.86 * representativePulse) + highlight * 0.86 * representativePulse
    globeTailEstimate = SIMD4(color * representativeOpacity, representativeOpacity)
  }

}

struct OrbitCamera {
  var longitude: Float = 0
  var latitude: Float = 0.3
  var radius: Float = 4.3
  var starPan = SIMD2<Float>.zero
  var starRadius: Float = 5
  static let tangent = tan(Float.pi / 12)
  var rotation: SIMD4<Float> { SIMD4(cos(longitude), sin(longitude), cos(latitude), sin(latitude)) }
  func project(_ p: SIMD3<Float>, rect: CGRect, star: Bool = false) -> CGPoint? {
    let r = rotation
    let z = r.y * p.x + r.x * p.z
    let v =
      star
      ? p - SIMD3(starPan.x, starPan.y, 0)
      : SIMD3(r.x * p.x - r.y * p.z, r.z * p.y - r.w * z, r.w * p.y + r.z * z)
    let distance = star ? starRadius : radius
    let eye = SIMD3<Float>(0, 0, distance)
    let ray = v - eye
    if !star {
      let nearest = eye + ray * simd_clamp(-simd_dot(eye, ray) / simd_length_squared(ray), 0, 1)
      if simd_length_squared(nearest) < 0.998 { return nil }
    }
    let dist = distance - v.z
    guard dist > 0.05 else { return nil }
    let scale = rect.height / CGFloat(2 * dist * Self.tangent)
    return CGPoint(x: rect.midX + CGFloat(v.x) * scale, y: rect.midY + CGFloat(v.y) * scale)
  }
}
