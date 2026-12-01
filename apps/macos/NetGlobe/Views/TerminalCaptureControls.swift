import AppKit
import SwiftUI

struct TerminalCaptureControls: View {
  let model: Workspace
  let session: TerminalCapture

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      if model.frame.sequence == 0 || model.frame.sourceState == 0 {
        Text(
          "Paste this command into Terminal and approve the macOS administrator prompt. Press Control-C in Terminal to stop."
        )
        Text(verbatim: session.command).font(.caption.monospaced()).textSelection(.enabled)
          .accessibilityIdentifier("terminalCaptureCommand")
        HStack {
          Button("Copy command") {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(session.command, forType: .string)
          }
          Button("Cancel") { model.activate(.demo("demo")) }
        }
      } else if model.frame.sourceState == 1 {
        HStack {
          Text("Terminal capture is running. Press Control-C in Terminal to stop.")
          Button("End session") { model.activate(.demo("demo")) }
        }
      } else {
        Text(
          model.frame.sourceState == 7
            ? String(localized: "Terminal capture ended.")
            : String(
              localized:
                "The capture stream could not be read. Check the command and authorization in Terminal."
            ))
        Button("Start a new session") { model.startTerminalCapture() }
      }
    }.frame(maxWidth: .infinity, alignment: .leading)
  }
}
