//
//  AgentAskPanel.swift
//  Hollow
//
//  A small floating “Tell the agent” panel so a mid-task instruction does
//  not take over the profile tab.
//

import AppKit
import SwiftUI

enum AgentAskPanel {
    @MainActor
    static func present(taskId: String, model: AppModel) {
        let panel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: 420, height: 160),
            styleMask: [.titled, .closable, .utilityWindow],
            backing: .buffered,
            defer: false
        )
        panel.title = "Tell the agent"
        panel.isFloatingPanel = true
        panel.level = .floating
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        let root = AgentAskForm(taskId: taskId, model: model) {
            panel.close()
        }
        panel.contentView = NSHostingView(rootView: root)
        panel.center()
        panel.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }
}

private struct AgentAskForm: View {
    let taskId: String
    var model: AppModel
    var onClose: () -> Void

    @State private var text = ""
    @State private var sending = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("The agent will see this on its next step. It will not auto-submit, purchase or post.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)

            TextEditor(text: $text)
                .font(Typo.small)
                .frame(minHeight: 64)
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .strokeBorder(Palette.stroke, lineWidth: 1)
                )

            HStack {
                Spacer()
                Button("Cancel") { onClose() }
                    .keyboardShortcut(.cancelAction)
                Button("Send") {
                    let message = text.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !message.isEmpty else { return }
                    sending = true
                    Task {
                        await model.messageAgentTask(id: taskId, text: message)
                        sending = false
                        onClose()
                    }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || sending)
            }
        }
        .padding(14)
        .frame(width: 420)
    }
}
