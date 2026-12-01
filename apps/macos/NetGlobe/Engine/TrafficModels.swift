import Foundation

enum TrafficSource: Equatable, Sendable {
  case demo(String)
  case replay(URL)
  case helper
  case terminal(TerminalCapture)
  #if DEBUG
    case devHelper
  #endif

  var localCapture: Bool {
    switch self {
    case .helper, .terminal: true
    #if DEBUG
      case .devHelper: true
    #endif
    default: false
    }
  }

  var title: String {
    switch self {
    case .demo: String(localized: "Synthetic demo")
    case .replay: String(localized: "PCAP replay")
    case .helper: String(localized: "Local capture")
    case .terminal: String(localized: "Terminal capture")
    #if DEBUG
      case .devHelper: String(localized: "Development capture helper")
    #endif
    }
  }
}

enum WorkspaceTab: String, CaseIterable {
  case globe, stars, connections, alerts

  var title: String {
    switch self {
    case .globe: String(localized: "Globe")
    case .stars: String(localized: "Star map")
    case .connections: String(localized: "Connections")
    case .alerts: String(localized: "Alerts")
    }
  }
}

struct Coordinate: Equatable, Sendable {
  var latitude: Float
  var longitude: Float

  var sphere: SIMD3<Float> {
    let lat = latitude * .pi / 180
    let lon = longitude * .pi / 180
    return SIMD3(cos(lat) * sin(lon), sin(lat), cos(lat) * cos(lon))
  }
}

struct AppRow: Identifiable, Sendable {
  let id: UInt32
  let name: String
  let group: String
  let iconPath: String
  let color: Int
  let up: Float
  let down: Float
  let flows: Int
  let risk: Int
  let spark: [Float]
  let star: SIMD3<Float>
  var customColor: UInt32? = nil
  var hidden = false
}

struct Place: Identifiable, Sendable {
  let id: UInt64
  let label: String
  let coordinate: Coordinate
  let kind: Int
  let up: Float
  let down: Float
  let risk: Int
  let flows: Int
}

struct Route: Identifiable, Sendable {
  let id: UInt64
  let app: UInt32
  let place: UInt64
  let up: Float
  let down: Float
  let flows: Int
  let risk: Int
}

struct Star: Identifiable, Sendable {
  let id: UInt64
  let label: String
  let position: SIMD3<Float>
  let anchor: Coordinate
  let up: Float
  let down: Float
}

struct StarLink: Sendable {
  let app: UInt32
  let star: UInt64
  let up: Float
  let down: Float
  let risk: Int
}

struct TrafficFrame: Sendable {
  var sequence: UInt64 = 0
  var timeUs: UInt64 = 0
  var sourceState: UInt8 = 0
  var home = Coordinate(latitude: 0, longitude: 0)
  var up: Float = 0
  var down: Float = 0
  var active: Int = 0
  var alerts: Int = 0
  var apps: [AppRow] = []
  var places: [Place] = []
  var routes: [Route] = []
  var stars: [Star] = []
  var links: [StarLink] = []
}

enum Selection: Hashable, Sendable {
  case app(UInt32)
  case place(UInt64)
  case route(UInt64)
  case flow(UInt64)
  case alert(UInt64)
  case star(UInt64)
}

struct FlowRow: Decodable, Identifiable, Sendable {
  let flowId: UInt64
  let appId: UInt32
  let app: String
  let proto: String
  let localIp: String
  let localPort: UInt16
  let remoteIp: String
  let remotePort: UInt16
  let bytesUp: UInt64
  let bytesDown: UInt64
  let upBps: Double
  let downBps: Double
  let host: String?
  let country: String?
  let city: String?
  let risk: String
  let reasons: [String]
  let firstSeenUs: UInt64
  let lastSeenUs: UInt64
  let ended: Bool
  let registrable, nameSource, groupKey, launchedBy, tcpState, signing, teamId: String?
  let path, proxyApp, organization: String?
  let asn, pid, confidence, score, privacyScore: Int?
  let rttUs: UInt64?
  let locationAccuracyKm: Double?
  let locationUncertain: Bool?
  var id: UInt64 { flowId }
  var endpoint: String { host.flatMap { $0.isEmpty ? nil : $0 } ?? remoteIp }
}

struct FlowPage: Decodable, Sendable {
  let total: Int
  let rows: [FlowRow]
  var snapshot: UInt64? = nil
}

struct AlertRow: Decodable, Identifiable, Sendable {
  let alertId: UInt64
  let appId: UInt32
  let app: String
  let host: String?
  let remoteIp: String?
  let country: String?
  let category: String
  let risk: String
  let score: Int
  let reasons: [String]
  let status: String
  let primarySignal: String?
  let registrable, teamId: String?
  let asn: UInt32?
  let hitCount: UInt64?
  var id: UInt64 { alertId }
}

struct AlertPage: Decodable, Sendable { let rows: [AlertRow] }
struct TrustEntry: Decodable, Identifiable, Sendable {
  let ruleId: UInt64
  let scope: String
  let appId: UInt32?
  let registrable, signal, country, teamId: String?
  let asn: UInt32?
  var id: UInt64 { ruleId }
}
struct TrackerListRow: Decodable, Identifiable, Sendable {
  let listId: UInt64
  let name: String
  let enabled: Bool
  let entries: Int
  var id: UInt64 { listId }
}
struct InspectorInfo: Decodable, Sendable {
  struct App: Decodable, Identifiable, Sendable {
    let appId: UInt32
    let name: String
    var id: UInt32 { appId }
  }
  let hosts: [String]?
  let apps: [App]?
  let flows: [FlowRow]?
  let asns: [UInt32]?
  let medianRttUs: UInt64?
  let locationUncertain: Bool?
}

struct DiagnosticStats: Codable, Sendable {
  struct Distribution: Codable, Sendable {
    let p50, p95: Double?
    let samples: Int
  }
  struct Latency: Codable, Sendable {
    var packetToFrameMs: Distribution?
    var frameToPresentMs: Distribution?
    var conservativeEndToEndP95Ms: Double?
    private enum CodingKeys: String, CodingKey {
      case packetToFrameMs = "packet_to_frame_ms"
      case frameToPresentMs = "frame_to_present_ms"
      case conservativeEndToEndP95Ms = "conservative_end_to_end_p95_ms"
    }
  }
  struct Capture: Codable, Sendable {
    let mode: String
    let dlt: UInt32
  }
  let source, sourceStatus: String
  let packets, flows, bytesUp, bytesDown, flowsEvicted, nowUs, learningUntilUs: UInt64
  let readOnly: Bool
  let capture: Capture?
  let helperStats: [String: UInt64]?
  var latency: Latency?
}

struct CountryRow: Decodable, Identifiable, Sendable {
  let iso: String
  let name: String
  let up: Double
  let down: Double
  let flows: Int
  var id: String { iso }
}

struct FlowFilter: Equatable, Sendable {
  var text = ""
  var appId: UInt32?
  var country: String?
  var proto: String?
  var state = "all"
  var minRisk: String?
  var historyDays: Int?
  var order = "rate"
  var descending = true
  var offset = 0
  static let pageSize = 100
}

struct SearchOption: Decodable, Identifiable, Sendable {
  let kind, label, value: String
  var id: String { kind + ":" + value }
}
struct HistoryMinute: Decodable, Sendable {
  let minute: Int64
  let group: String
  let bytesUp, bytesDown, flows: UInt64
}

enum Rate {
  static func string(_ value: Double, perSecond: Bool = true) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"]
    var amount = max(0, value)
    var i = 0
    while amount >= 1000 && i < units.count - 1 {
      amount /= 1000
      i += 1
    }
    let text = amount.formatted(.number.precision(.fractionLength(i == 0 || amount >= 100 ? 0 : 1)))
    return "\(text) \(units[i])" + (perSecond ? "/s" : "")
  }
}
