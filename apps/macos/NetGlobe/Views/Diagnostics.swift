import AppKit
import Foundation
import NetGlobeCore
import OSLog
import SwiftUI
import UniformTypeIdentifiers

enum DiagnosticArchive {
  struct Configuration: Codable, Sendable {
    let retentionDays: Int
    let recordHostnames, showLan, loopbackCapture, mergeProxyTraffic: Bool
    let sensitivity: String
    init(_ settings: EngineClient.Settings) {
      retentionDays = settings.retentionDays
      recordHostnames = settings.recordHostnames
      showLan = settings.showLan
      loopbackCapture = settings.loopbackCapture
      mergeProxyTraffic = settings.mergeProxyTraffic
      sensitivity = settings.sensitivity
    }
  }
  static func write(to destination: URL, stats: DiagnosticStats, settings: EngineClient.Settings)
    throws
  {
    let fm = FileManager.default
    let work = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    let source = work.appendingPathComponent("diagnostics")
    let archive = work.appendingPathComponent("diagnostics.zip")
    try fm.createDirectory(at: source, withIntermediateDirectories: true)
    defer { try? fm.removeItem(at: work) }
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
    try encoder.encode(stats).write(to: source.appendingPathComponent("stats.json"))
    try encoder.encode(Configuration(settings)).write(
      to: source.appendingPathComponent("settings.json"))
    let versions = [
      "app": String(cString: ng_build_version()), "abi": String(ng_abi_version()),
      "os": ProcessInfo.processInfo.operatingSystemVersionString,
    ]
    try encoder.encode(versions).write(to: source.appendingPathComponent("versions.json"))
    let store = try OSLogStore(scope: .currentProcessIdentifier)
    let start = Date().addingTimeInterval(-3600)
    let entries = try store.getEntries(
      at: store.position(date: start),
      matching: NSPredicate(
        format: "subsystem == %@ AND category == %@", "io.github.flamingoff.netglobe", "engine"))
    let allowed: Set<String> = [
      "engine.open", "engine.ready", "engine.failed", "engine.stop",
      "engine.ffi.failed", "engine.ffi.error", "engine.ffi.warning", "engine.ffi.event",
    ]
    let iso = ISO8601DateFormatter()
    var events: [String] = []
    for case let line as OSLogEntryLog in entries
    where line.date >= start && allowed.contains(line.composedMessage) {
      events.append(iso.string(from: line.date) + " " + line.composedMessage)
    }
    try events.joined(separator: "\n").write(
      to: source.appendingPathComponent("engine.log"), atomically: true, encoding: .utf8)
    let task = Process()
    task.executableURL = URL(fileURLWithPath: "/usr/bin/ditto")
    task.arguments = ["-c", "-k", "--norsrc", source.path, archive.path]
    try task.run()
    task.waitUntilExit()
    guard task.terminationReason == .exit && task.terminationStatus == 0 else {
      throw EngineFailure(message: String(localized: "Unable to create the diagnostics archive."))
    }
    try Data(contentsOf: archive, options: .mappedIfSafe).write(to: destination, options: .atomic)
  }
}

struct DiagnosticsView: View {
  @Bindable var model: Workspace
  @State private var stats: DiagnosticStats?
  @State private var error: String?
  @State private var confirm = false
  @State private var exporting = false
  var body: some View {
    Form {
      Section("Source") {
        LabeledContent("Source", value: model.source.title)
        LabeledContent("Status", value: model.status)
        if let capture = stats?.capture {
          LabeledContent("Capture mode", value: capture.mode)
          LabeledContent("Data link type", value: String(capture.dlt))
        }
      }
      if let stats {
        Section("Engine") {
          LabeledContent("Packets", value: stats.packets.formatted())
          LabeledContent("Connections", value: stats.flows.formatted())
          LabeledContent("Evicted connections", value: stats.flowsEvicted.formatted())
          LabeledContent("Upload", value: Rate.string(Double(stats.bytesUp), perSecond: false))
          LabeledContent("Download", value: Rate.string(Double(stats.bytesDown), perSecond: false))
        }
        if model.source.localCapture {
          Section("Live capture latency") {
            latencyRow("Packet to engine frame", stats.latency?.packetToFrameMs)
            latencyRow("Engine frame to screen", stats.latency?.frameToPresentMs)
            LabeledContent("End-to-end p95 estimate") {
              if let estimate = stats.latency?.conservativeEndToEndP95Ms {
                Text("\(estimate, specifier: "%.1f") ms")
              } else {
                Text("Awaiting samples").foregroundStyle(.secondary)
              }
            }
          }
        }
        if let helper = stats.helperStats, !helper.isEmpty {
          Section("Capture component") {
            ForEach(helper.keys.sorted(), id: \.self) { key in
              LabeledContent {
                Text(verbatim: (helper[key] ?? 0).formatted())
              } label: {
                Text(verbatim: key)
              }
            }
          }
        }
      }
      if let error { Text(verbatim: error).foregroundStyle(.orange).textSelection(.enabled) }
      Button("Export diagnostics…") { confirm = true }
        .disabled(stats == nil || exporting)
    }.formStyle(.grouped).frame(minWidth: 440, minHeight: 380)
      .task(id: model.source) {
        stats = nil
        while !Task.isCancelled {
          do {
            var current = try await model.client.diagnostics()
            guard !Task.isCancelled else { return }
            if model.source.localCapture {
              var latency = current.latency ?? DiagnosticStats.Latency()
              latency.frameToPresentMs = model.presentation.distribution()
              if let packet = latency.packetToFrameMs, packet.samples > 0,
                let first = packet.p95,
                let second = latency.frameToPresentMs?.p95
              {
                latency.conservativeEndToEndP95Ms = first + second
              }
              current.latency = latency
            }
            stats = current
          } catch {
            if !model.connecting && !Task.isCancelled { self.error = error.localizedDescription }
          }
          do { try await Task.sleep(for: .seconds(1)) } catch { return }
        }
      }
      .confirmationDialog("Export diagnostics?", isPresented: $confirm) {
        Button("Choose destination…") { export() }
      } message: {
        Text(
          "Includes counters, versions, recording preferences and engine start/stop events from the past hour."
        )
      }
  }
  @ViewBuilder private func latencyRow(
    _ title: LocalizedStringKey, _ metric: DiagnosticStats.Distribution?
  ) -> some View {
    LabeledContent {
      if let metric, metric.samples > 0, let p50 = metric.p50, let p95 = metric.p95 {
        Text(
          "p50 \(p50, specifier: "%.1f") ms · p95 \(p95, specifier: "%.1f") ms · \(metric.samples) samples"
        )
      } else {
        Text("Awaiting samples").foregroundStyle(.secondary)
      }
    } label: {
      Text(title)
    }
  }
  private func export() {
    guard let stats else { return }
    let panel = NSSavePanel()
    panel.allowedContentTypes = [.zip]
    panel.nameFieldStringValue = "NetGlobe-diagnostics.zip"
    guard panel.runModal() == .OK, let url = panel.url else { return }
    exporting = true
    error = nil
    Task {
      defer { exporting = false }
      do {
        let settings = try await model.client.settings()
        try await Task.detached(priority: .utility) {
          try DiagnosticArchive.write(to: url, stats: stats, settings: settings)
        }.value
      } catch { self.error = error.localizedDescription }
    }
  }
}
