import AppKit
import SwiftUI

@MainActor private enum Icons {
  static let cache: NSCache<NSString, NSImage> = {
    let result = NSCache<NSString, NSImage>()
    result.countLimit = 256
    return result
  }()
  static func find(_ app: AppRow) -> NSImage? {
    let key = (app.group + "\n" + app.iconPath) as NSString
    if let icon = cache.object(forKey: key) { return icon }
    var candidate: URL?
    if app.group.hasPrefix("bundle:") {
      candidate = NSWorkspace.shared.urlForApplication(
        withBundleIdentifier: String(app.group.dropFirst(7)))
    }
    if candidate == nil && app.iconPath.hasPrefix("/") {
      candidate = URL(fileURLWithPath: app.iconPath)
    }
    guard let candidate else { return nil }
    let roots = [
      "/Applications/", "/System/Applications/", "/System/Library/", "/Library/",
      FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Applications").path
        + "/",
    ]
    let path = candidate.standardizedFileURL.path
    guard roots.contains(where: path.hasPrefix) else { return nil }
    let resolved = candidate.resolvingSymlinksInPath().path
    guard roots.contains(where: resolved.hasPrefix),
      FileManager.default.fileExists(atPath: resolved)
    else { return nil }
    let icon = NSWorkspace.shared.icon(forFile: resolved)
    cache.setObject(icon, forKey: key)
    return icon
  }
}

struct AppIcon: View {
  let app: AppRow
  @State private var image: NSImage?
  var body: some View {
    Group {
      if let image {
        Image(nsImage: image).resizable().interpolation(.high).scaledToFit()
      } else {
        Image(systemName: "app.dashed").resizable().scaledToFit().foregroundStyle(.secondary)
      }
    }.task(id: app.group + "\n" + app.iconPath) { image = Icons.find(app) }
  }
}

struct AppColorEditor: View {
  let model: Workspace
  let app: AppRow
  @Environment(\.dismiss) private var dismiss
  @State private var color: Color
  @State private var saving = false
  @State private var issue: String?
  init(model: Workspace, app: AppRow) {
    self.model = model
    self.app = app
    _color = State(
      initialValue: Palette.color(
        app.color, accessible: UserDefaults.standard.bool(forKey: "ui.colorblind"),
        override: app.customColor))
  }
  private var rgb: UInt32? {
    guard let value = NSColor(color).usingColorSpace(.sRGB) else { return nil }
    func byte(_ x: CGFloat) -> UInt32 { UInt32((max(0, min(1, x)) * 255).rounded()) }
    return (byte(value.redComponent) << 16) | (byte(value.greenComponent) << 8)
      | byte(value.blueComponent)
  }
  private var lowContrast: Bool {
    guard let rgb else { return false }
    func y(_ c: SIMD3<Float>) -> Float { c.x * 0.2126 + c.y * 0.7152 + c.z * 0.0722 }
    let a = y(Palette.linear(Palette.components(rgb)))
    let b = y(Palette.linear(Palette.components(0x1B2A41)))
    return (max(a, b) + 0.05) / (min(a, b) + 0.05) < 3
  }
  private var nearRisk: Bool {
    guard let rgb else { return false }
    let c = Palette.linear(Palette.components(rgb))
    let l = cbrtf(0.41222147 * c.x + 0.53633255 * c.y + 0.05144599 * c.z)
    let m = cbrtf(0.21190350 * c.x + 0.68069955 * c.y + 0.10739696 * c.z)
    let s = cbrtf(0.08830246 * c.x + 0.28171884 * c.y + 0.62997870 * c.z)
    let a = 1.97799850 * l - 2.42859221 * m + 0.45059371 * s
    let b = 0.02590404 * l + 0.78277177 * m - 0.80867577 * s
    let h = (atan2(b, a) * 180 / .pi + 360).truncatingRemainder(dividingBy: 360)
    return hypot(a, b) >= 0.08 && (h >= 345 || h <= 95)
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text(verbatim: app.name).font(.title2.bold())
      ColorPicker("Application color", selection: $color, supportsOpacity: false)
      if lowContrast { Text("This color has low contrast against land.").foregroundStyle(.orange) }
      if nearRisk {
        Text("This color is close to the risk indicator colors.").foregroundStyle(.orange)
      }
      if let issue { Text(verbatim: issue).foregroundStyle(.orange) }
      HStack {
        Button("Restore default color") { save(nil) }
        Spacer()
        Button("Cancel") { dismiss() }
        Button("Save") { if let rgb { save(String(format: "#%06X", rgb)) } }.keyboardShortcut(
          .defaultAction)
      }.disabled(saving)
    }.padding(22).frame(width: 410)
  }
  private func save(_ hex: String?) {
    saving = true
    Task {
      defer { saving = false }
      do {
        let value: Any = hex.map { $0 as Any } ?? NSNull()
        let args = try JSONSerialization.data(withJSONObject: ["appId": app.id, "rgb": value])
        _ = try await model.client.commandResult("apps.set_color", data: args)
        dismiss()
      } catch { issue = error.localizedDescription }
    }
  }
}
