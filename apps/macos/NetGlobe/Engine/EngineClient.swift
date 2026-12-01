import Darwin
import Foundation
import NetGlobeCore

struct EngineFailure: LocalizedError, Sendable {
  let message: String
  var code: String? = nil
  var errorDescription: String? { message }
}

private struct Reply<Payload: Decodable>: Decodable {
  struct Failure: Decodable {
    let message: String
    let code: String?
  }
  let ok: Bool
  let result: Payload?
  let error: Failure?
}

private final class NativeSession {
  let handle: OpaquePointer
  let messages: EngineMessages
  init(_ handle: OpaquePointer, messages: EngineMessages) {
    self.handle = handle
    self.messages = messages
  }
  deinit {
    _ = ng_engine_stop(handle)
    ng_engine_destroy(handle)
  }
}

// Rust can deliver callbacks on its own thread. Its destroy call joins the dispatcher.
final class EngineMessages: @unchecked Sendable {
  private let lock = NSLock()
  private var failure: String?
  private var fatal = false
  private var results: [String: Data] = [:]
  private var pending: Set<String> = []
  func receive(_ data: Data) {
    guard let event = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
      let type = event["type"] as? String, let result = event["data"] as? [String: Any]
    else { return }
    if type == "engine.state", result["state"] as? String == "failed" {
      lock.withLock { fatal = true }
      return
    }
    guard type == "command.result" else { return }
    if let id = result["requestId"] as? String,
      let encoded = try? JSONSerialization.data(withJSONObject: result)
    {
      lock.withLock { if pending.contains(id) { results[id] = encoded } }
    } else if result["ok"] as? Bool == false, let error = result["error"] as? [String: Any],
      let text = error["message"] as? String
    {
      lock.withLock { failure = text }
    }
  }
  func take() -> String? {
    lock.withLock {
      defer { failure = nil }
      return failure
    }
  }
  func takeFatal() -> Bool {
    lock.withLock {
      defer { fatal = false }
      return fatal
    }
  }
  func expect(_ id: String) { lock.withLock { _ = pending.insert(id) } }
  func forget(_ id: String) {
    lock.withLock {
      pending.remove(id)
      results.removeValue(forKey: id)
    }
  }
  func result(_ id: String) -> Data? { lock.withLock { results.removeValue(forKey: id) } }
}

actor EngineClient {
  private var session: NativeSession?
  private var flowSnapshot: (filter: FlowFilter, id: UInt64, created: ContinuousClock.Instant)?

  private func check(_ status: Int32) throws {
    guard status == 0 else {
      throw EngineFailure(message: String(cString: ng_status_name(status)))
    }
  }

  func open(_ source: TrafficSource, dataDirectory: URL? = nil) throws {
    #if os(macOS)
      EngineLogging.install()
    #endif
    close()
    let directory =
      try dataDirectory
      ?? FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: false
      )
      .appendingPathComponent("NetGlobe")
    let kind: UInt32
    let argument: String
    switch source {
    case .demo(let name): (kind, argument) = (2, name)
    case .replay(let url): (kind, argument) = (3, url.path)
    case .helper: (kind, argument) = (0, "")
    case .terminal(let capture): (kind, argument) = (UInt32(NG_SOURCE_TERMINAL), capture.pipe.path)
    #if DEBUG
      case .devHelper: (kind, argument) = (1, "")
    #endif
    }
    let values = [
      directory.path, Bundle.main.resourcePath ?? "", String(cString: ng_build_version()),
      Bundle.main.preferredLocalizations.first ?? "en", TimeZone.current.identifier, argument,
    ].map { strdup($0) }
    defer { for value in values { free(value) } }
    guard values.allSatisfy({ $0 != nil }) else {
      throw EngineFailure(message: String(localized: "Insufficient memory."))
    }
    var config = NgConfig()
    config.struct_size = UInt32(MemoryLayout<NgConfig>.size)
    config.source_kind = kind
    config.flags = kind == 2 ? 2 : (kind == 3 ? 3 : 0)
    config.data_dir = UnsafePointer(values[0])
    config.resources_dir = UnsafePointer(values[1])
    config.app_version = UnsafePointer(values[2])
    config.locale = UnsafePointer(values[3])
    config.timezone = UnsafePointer(values[4])
    config.source_arg = kind < 2 ? nil : UnsafePointer(values[5])
    let messages = EngineMessages()
    config.event_ctx = Unmanaged.passUnretained(messages).toOpaque()
    config.on_event = { context, bytes, count in
      guard let context, let bytes, count <= 1_048_576 else { return }
      Unmanaged<EngineMessages>.fromOpaque(context).takeUnretainedValue()
        .receive(Data(bytes: bytes, count: count))
    }
    var handle: OpaquePointer?
    try check(ng_engine_create(&config, &handle))
    guard let handle else { throw EngineFailure(message: String(localized: "Engine unavailable.")) }
    let native = NativeSession(handle, messages: messages)
    try check(ng_engine_start(handle))
    session = native
  }

  func close() {
    session = nil
    flowSnapshot = nil
  }
  func lastFailure() -> String? { session?.messages.take() }
  func failed() -> Bool { session?.messages.takeFatal() ?? false }

  private func query<T: Decodable>(_ name: String, _ args: [String: Any], as: T.Type) throws -> T {
    guard let session else {
      throw EngineFailure(message: String(localized: "Engine unavailable."))
    }
    let request = try JSONSerialization.data(withJSONObject: ["op": name, "args": args])
    let response = try request.withUnsafeBytes { raw in
      var output = NgBuf()
      try check(
        ng_engine_query(
          session.handle, raw.bindMemory(to: UInt8.self).baseAddress, raw.count, &output))
      defer { ng_buf_free(output) }
      guard let ptr = output.ptr, output.len <= 16 * 1024 * 1024 else {
        throw EngineFailure(message: String(localized: "Invalid engine response."))
      }
      return Data(bytes: ptr, count: output.len)
    }
    let reply = try JSONDecoder().decode(Reply<T>.self, from: response)
    guard reply.ok, let result = reply.result else {
      throw EngineFailure(
        message: reply.error?.message ?? String(localized: "Invalid engine response."),
        code: reply.error?.code)
    }
    return result
  }

  func command(_ operation: String, data: Data) throws {
    try enqueue(operation, data: data, id: nil)
  }

  private func enqueue(_ operation: String, data: Data, id: String?) throws {
    guard let session else {
      throw EngineFailure(message: String(localized: "Engine unavailable."))
    }
    let args = try JSONSerialization.jsonObject(with: data)
    var envelope: [String: Any] = ["op": operation, "args": args]
    if let id { envelope["requestId"] = id }
    let request = try JSONSerialization.data(withJSONObject: envelope)
    try request.withUnsafeBytes { raw in
      try check(
        ng_engine_command(session.handle, raw.bindMemory(to: UInt8.self).baseAddress, raw.count))
    }
  }

  func commandResult(_ operation: String, data: Data) async throws -> Data {
    guard let session else {
      throw EngineFailure(message: String(localized: "Engine unavailable."))
    }
    let id = UUID().uuidString
    let messages = session.messages
    messages.expect(id)
    defer { messages.forget(id) }
    try enqueue(operation, data: data, id: id)
    let deadline = ContinuousClock.now.advanced(by: .seconds(120))
    while ContinuousClock.now < deadline, self.session === session {
      if let reply = messages.result(id) {
        guard let value = try JSONSerialization.jsonObject(with: reply) as? [String: Any],
          value["ok"] as? Bool == true
        else {
          let decoded = try? JSONSerialization.jsonObject(with: reply) as? [String: Any]
          let error = decoded?["error"] as? [String: Any]
          throw EngineFailure(
            message: error?["message"] as? String ?? String(localized: "Invalid engine response."))
        }
        return try JSONSerialization.data(
          withJSONObject: value["result"] ?? NSNull(), options: .fragmentsAllowed)
      }
      try await Task.sleep(for: .milliseconds(50))
    }
    throw EngineFailure(message: String(localized: "The engine did not confirm the import."))
  }

  private func selection(_ filter: FlowFilter) -> [String: Any] {
    var fields: [String: Any] = ["text": filter.text, "state": filter.state]
    if let app = filter.appId { fields["appId"] = app }
    if let country = filter.country { fields["country"] = country }
    if let proto = filter.proto { fields["proto"] = proto }
    if let minRisk = filter.minRisk { fields["minRisk"] = minRisk }
    var args: [String: Any] = ["filter": fields]
    if let days = filter.historyDays, days > 0 {
      args["fromUs"] = UInt64(
        max(0, Date().timeIntervalSince1970 - Double(days) * 86_400) * 1_000_000)
    }
    return args
  }
  func flows(_ filter: FlowFilter, limit: Int = FlowFilter.pageSize) throws -> FlowPage {
    var args = selection(filter)
    args.merge([
      "sort": ["key": filter.order, "desc": filter.descending],
      "offset": filter.offset, "limit": min(500, max(0, limit)),
    ]) { _, new in new }
    if filter.historyDays != nil {
      return try query("history.flows", args, as: FlowPage.self)
    }
    var key = filter
    key.offset = 0
    if filter.offset > 0, let cached = flowSnapshot, cached.filter == key,
      cached.created.duration(to: .now) < .seconds(2)
    {
      args["snapshot"] = cached.id
      do {
        return try query("flows.list", args, as: FlowPage.self)
      } catch let error as EngineFailure where error.code == "not_found" {
        args.removeValue(forKey: "snapshot")
      }
    }
    let page = try query("flows.list", args, as: FlowPage.self)
    flowSnapshot = page.snapshot.map { (filter: key, id: $0, created: ContinuousClock.now) }
    return page
  }

  func alerts() throws -> [AlertRow] {
    try query("alerts.list", ["limit": 200], as: AlertPage.self).rows
  }
  func trustRules() throws -> [TrustEntry] { try query("trust.list", [:], as: [TrustEntry].self) }
  func trackerLists() throws -> [TrackerListRow] {
    try query("trackers.lists", [:], as: [TrackerListRow].self)
  }
  func inspect(_ choice: Selection) throws -> InspectorInfo? {
    switch choice {
    case .place(let id): try query("nodes.get", ["nodeId": id], as: InspectorInfo.self)
    case .route(let id): try query("arcs.get", ["arcId": id], as: InspectorInfo.self)
    case .star(let id): try query("star.get", ["entityId": id], as: InspectorInfo.self)
    default: nil
    }
  }

  func countries() throws -> [CountryRow] {
    try query("countries.top", ["limit": 10], as: [CountryRow].self)
  }
  func search(_ value: String) throws -> [SearchOption] {
    try query("search.suggest", ["text": value, "limit": 8], as: [SearchOption].self)
  }
  func history(from: UInt64, to: UInt64, group: String) throws -> [HistoryMinute] {
    try query(
      "history.minutes", ["fromUs": from, "toUs": to, "groupBy": group], as: [HistoryMinute].self)
  }

  struct GeoSlot: Decodable, Sendable {
    let active: Bool
    let type: String?
    let buildEpoch: Int64?
    let source: String
    let expired: Bool
  }
  private struct GeoStatus: Decodable { let slots: [String: GeoSlot] }
  func geoSlots() throws -> [String: GeoSlot] {
    try query("geo.status", [:], as: GeoStatus.self).slots
  }
  func diagnostics() throws -> DiagnosticStats {
    try query("diag.stats", [:], as: DiagnosticStats.self)
  }

  private struct ExportResult: Decodable { let rows: Int }
  func export(to path: String, format: String, filter: FlowFilter) throws -> Int {
    var args = selection(filter)
    args["scope"] = filter.historyDays == nil ? "live" : "history"
    args["path"] = path
    args["format"] = format
    return try query("export.flows", args, as: ExportResult.self).rows
  }

  enum Interfaces: Codable, Sendable, Hashable {
    case all
    case only([String])
    init(from decoder: Decoder) throws {
      let field = try decoder.singleValueContainer()
      if let list = try? field.decode([String].self) {
        self = .only(list)
      } else {
        let value = try field.decode(String.self)
        guard value == "all" else {
          throw EngineFailure(message: String(localized: "Invalid engine response."))
        }
        self = .all
      }
    }
    func encode(to encoder: Encoder) throws {
      var field = encoder.singleValueContainer()
      switch self {
      case .all: try field.encode("all")
      case .only(let list): try field.encode(list)
      }
    }
  }
  struct Settings: Codable, Sendable, Equatable {
    var retentionDays: Int = 7
    var recordHostnames = true
    var showLan = false
    var sensitivity = "standard"
    var interfaces = Interfaces.all
    var loopbackCapture = true
    var mergeProxyTraffic = true
    init() {}
    init(from decoder: Decoder) throws {
      let fields = try decoder.container(keyedBy: CodingKeys.self)
      retentionDays = try fields.decodeIfPresent(Int.self, forKey: .retentionDays) ?? 7
      recordHostnames = try fields.decodeIfPresent(Bool.self, forKey: .recordHostnames) ?? true
      showLan = try fields.decodeIfPresent(Bool.self, forKey: .showLan) ?? false
      sensitivity = try fields.decodeIfPresent(String.self, forKey: .sensitivity) ?? "standard"
      interfaces = try fields.decodeIfPresent(Interfaces.self, forKey: .interfaces) ?? .all
      loopbackCapture = try fields.decodeIfPresent(Bool.self, forKey: .loopbackCapture) ?? true
      mergeProxyTraffic = try fields.decodeIfPresent(Bool.self, forKey: .mergeProxyTraffic) ?? true
    }
  }
  func settings() throws -> Settings { try query("settings.get", [:], as: Settings.self) }
  func retention() throws -> Int { try settings().retentionDays }
  func saveSettings(_ value: Settings) async throws -> Settings {
    _ = try await commandResult("settings.set", data: JSONEncoder().encode(["patch": value]))
    return try settings()
  }

  func frame(after sequence: UInt64) -> TrafficFrame? {
    guard let session, let handle = ng_frame_acquire(session.handle, sequence) else { return nil }
    defer { ng_frame_release(handle) }
    let view = ng_frame_view(handle)
    guard let h = view.header?.pointee, h.magic == 0x3146_474E,
      h.abi_version == ng_abi_version(), view.strings_len <= 1_048_576,
      view.app_count <= 1000, view.node_count <= 2000, view.arc_count <= 5000,
      view.star_entity_count <= 600, view.star_edge_count <= 3000
    else { return nil }
    func label(_ ref: NgStrRef) -> String {
      guard ref.len > 0, ref.off <= view.strings_len, ref.len <= view.strings_len - ref.off,
        let strings = view.strings
      else { return "" }
      return String(
        decoding: UnsafeBufferPointer(start: strings + Int(ref.off), count: Int(ref.len)),
        as: UTF8.self)
    }
    var state = TrafficFrame(
      sequence: h.seq, timeUs: h.engine_time_us, sourceState: h.source_state,
      home: Coordinate(latitude: h.home_lat, longitude: h.home_lon),
      up: h.total_up_bps, down: h.total_down_bps, active: Int(h.flows_active),
      alerts: Int(h.alert_new_count))
    if let p = view.apps {
      state.apps = UnsafeBufferPointer(start: p, count: Int(view.app_count)).map { a in
        let spark = withUnsafeBytes(of: a.spark) { Array($0.bindMemory(to: Float.self)) }
        return AppRow(
          id: a.app_id, name: label(a.display_name), group: label(a.group_key),
          iconPath: label(a.icon_path), color: Int(a.color_index), up: a.up_bps, down: a.down_bps,
          flows: Int(a.flows_active), risk: Int(a.risk), spark: spark,
          star: SIMD3(a.star_pos.0, a.star_pos.1, a.star_pos.2),
          customColor: (a.flags & UInt8(NG_APP_COLOR_OVERRIDE)) == 0 ? nil : a.color_override,
          hidden: (a.flags & UInt8(NG_APP_HIDDEN)) != 0)
      }
    }
    if let p = view.nodes {
      state.places = UnsafeBufferPointer(start: p, count: Int(view.node_count)).map { n in
        Place(
          id: n.id, label: label(n.label),
          coordinate: Coordinate(latitude: n.lat, longitude: n.lon),
          kind: Int(n.kind), up: n.up_bps, down: n.down_bps, risk: Int(n.risk),
          flows: Int(n.flows_active))
      }
    }
    if let p = view.arcs {
      state.routes = UnsafeBufferPointer(start: p, count: Int(view.arc_count)).compactMap { a in
        guard Int(a.node_index) < state.places.count else { return nil }
        return Route(
          id: a.id, app: a.app_id, place: state.places[Int(a.node_index)].id,
          up: a.up_bps, down: a.down_bps, flows: Int(a.flows_active), risk: Int(a.risk))
      }
    }
    if let p = view.star_entities {
      state.stars = UnsafeBufferPointer(start: p, count: Int(view.star_entity_count)).map { s in
        Star(
          id: s.id, label: label(s.label), position: SIMD3(s.pos.0, s.pos.1, s.pos.2),
          anchor: Coordinate(latitude: s.anchor_lat, longitude: s.anchor_lon), up: s.up_bps,
          down: s.down_bps)
      }
    }
    if let p = view.star_edges {
      state.links = UnsafeBufferPointer(start: p, count: Int(view.star_edge_count)).compactMap {
        edge in
        guard Int(edge.app_slot) < state.apps.count, Int(edge.entity_index) < state.stars.count
        else { return nil }
        return StarLink(
          app: state.apps[Int(edge.app_slot)].id, star: state.stars[Int(edge.entity_index)].id,
          up: edge.up_bps, down: edge.down_bps, risk: Int(edge.risk))
      }
    }
    return state
  }
}
