import Charts
import SwiftUI

struct HistoryChart: View {
  let model: Workspace
  @State private var group = "app"
  @State private var selected = ""
  @State private var minutes = 60
  @State private var raw: [HistoryMinute] = []
  @State private var issue: String?

  private struct Bucket: Identifiable {
    let id: Int64
    var up: Double = 0
    var down: Double = 0
    var date: Date { Date(timeIntervalSince1970: Double(id) * 60) }
  }
  private var series: [Bucket] {
    let width: Int64 = minutes > 60 ? 10 : 1
    var values: [Int64: Bucket] = [:]
    for v in raw where selected.isEmpty || v.group == selected {
      let id = (v.minute / width) * width
      values[id, default: Bucket(id: id)].up += Double(v.bytesUp)
      values[id, default: Bucket(id: id)].down += Double(v.bytesDown)
    }
    return values.values.sorted { $0.id < $1.id }
  }
  private var groups: [String] { Set(raw.map(\.group)).sorted() }
  private func name(_ groupID: String) -> String {
    if group == "app", let id = UInt32(groupID) {
      return model.frame.apps.first { $0.id == id }?.name ?? "#" + groupID
    }
    return Locale.current.localizedString(forRegionCode: groupID) ?? groupID
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 5) {
      HStack {
        Text("Recorded traffic").font(.headline)
        Spacer()
        Picker("Period", selection: $minutes) {
          Text("Last hour").tag(60)
          Text("Last 24 hours").tag(1440)
        }.labelsHidden().fixedSize()
        Picker("Group by", selection: $group) {
          Text("Application").tag("app")
          Text("Country").tag("country")
        }.labelsHidden().fixedSize()
        Picker("Group", selection: $selected) {
          Text("All groups").tag("")
          ForEach(groups, id: \.self) { Text(verbatim: name($0)).tag($0) }
        }.labelsHidden().frame(maxWidth: 150)
      }
      if let issue {
        Text(verbatim: issue).foregroundStyle(.orange)
      } else if raw.isEmpty {
        Text("No recorded traffic in this period.").font(.caption).foregroundStyle(.secondary)
      } else {
        Chart(series) { b in
          BarMark(x: .value("Time", b.date), y: .value("Bytes", b.up))
            .foregroundStyle(by: .value("Direction", String(localized: "Upload")))
          BarMark(x: .value("Time", b.date), y: .value("Bytes", b.down))
            .foregroundStyle(by: .value("Direction", String(localized: "Download")))
        }
        .chartForegroundStyleScale(range: [Color.cyan, Color.indigo])
        .chartYAxis {
          AxisMarks(values: .automatic(desiredCount: 3)) { value in
            AxisGridLine()
            AxisValueLabel {
              if let amount = value.as(Double.self) {
                Text(verbatim: Rate.string(amount, perSecond: false))
              }
            }
          }
        }.frame(height: 115).accessibilityLabel("Recorded traffic")
        if raw.count == 10_000 { Text("Chart limited to 10,000 recorded groups.").font(.caption) }
      }
    }.padding(.horizontal, 14).padding(.vertical, 8)
      .onChange(of: group) { _, _ in selected = "" }
      .task(id: "\(minutes)-\(group)-\(model.source.title)") {
        raw = []
        while !Task.isCancelled {
          do {
            let now = Date().timeIntervalSince1970
            let rows = try await model.client.history(
              from: UInt64(max(0, now - Double(minutes) * 60) * 1_000_000),
              to: UInt64(now * 1_000_000), group: group)
            guard !Task.isCancelled else { return }
            raw = rows
            if !selected.isEmpty && !groups.contains(selected) { selected = "" }
            issue = nil
          } catch { if !Task.isCancelled { issue = error.localizedDescription } }
          do { try await Task.sleep(for: .seconds(30)) } catch { return }
        }
      }
  }
}
