//
//  LogView.swift
//  Hollow
//
//  The server's own stdout and stderr, including startup failures.
//

import SwiftUI

struct LogView: View {
    enum SubsystemFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case teamRuns = "Team Runs"
        case watchers = "Watchers"
        case schedules = "Schedules"
        case browser = "Browser"
        case warnings = "Warnings"
        var id: String { rawValue }
    }

    @Bindable var model: AppModel
    @State private var lines: [String]
    @State private var autoScroll = true
    @State private var filter = ""
    @State private var subsystemFilter: SubsystemFilter = .all
    @State private var confirmClear = false

    init(model: AppModel, initialLines: [String] = []) {
        self.model = model
        self._lines = State(initialValue: initialLines)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            Rectangle().fill(Palette.stroke).frame(height: 1)
            logBody
        }
        .task {
            // Keep pipe reads independent of the UI actor; poll the retained buffer.
            while !Task.isCancelled {
                lines = model.server.logBox.drain()
                try? await Task.sleep(for: .milliseconds(700))
            }
        }
    }

    private var filteredLines: [String] {
        let q = filter.trimmingCharacters(in: .whitespacesAndNewlines)
        return lines.filter { line in
            let matchesSubsystem: Bool = {
                switch subsystemFilter {
                case .all:
                    return true
                case .teamRuns:
                    return line.contains("orchestration_") || line.contains("orchestrator")
                case .watchers:
                    return line.contains("proactive_") || line.contains("cognitive")
                case .schedules:
                    return line.contains("schedule_")
                case .browser:
                    return line.contains("hollow_api::agent") || line.contains("hollow_api::launch") || line.contains("hollow_cdp")
                case .warnings:
                    let up = line.uppercased()
                    return up.contains("WARN") || up.contains("ERROR") || up.contains("FATAL")
                }
            }()
            guard matchesSubsystem else { return false }
            guard !q.isEmpty else { return true }
            return line.localizedCaseInsensitiveContains(q)
        }
    }

    private var hasFilter: Bool {
        subsystemFilter != .all || !filter.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Server log")
                    .font(.system(.title, weight: .semibold))
                    .foregroundStyle(Palette.text)
                Text(hasFilter ? "\(filteredLines.count) of \(lines.count) retained lines match" : "\(lines.count) retained lines · up to 500 shown")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                if let location = model.server.logBox.location {
                    Text(location.path)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                        .textSelection(.enabled)
                        .lineLimit(2)
                        .truncationMode(.middle)
                        .help(location.path)
                } else {
                    Text("A log file may be created when the server starts.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }
            }

            SearchField(placeholder: "Filter log lines", text: $filter)
                .accessibilityLabel("Filter log lines")
                .accessibilityHint("Shows lines containing the entered text")

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(SubsystemFilter.allCases) { f in
                        let selected = subsystemFilter == f
                        Button {
                            subsystemFilter = f
                        } label: {
                            Text(f.rawValue)
                                .font(.system(size: 12, weight: selected ? .semibold : .medium))
                                .foregroundStyle(selected ? Palette.text : Palette.textDim)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 5)
                                .background(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .fill(selected ? Palette.raised : Palette.inset)
                                )
                                .overlay(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .strokeBorder(selected ? Palette.accent.opacity(0.45) : Palette.stroke, lineWidth: 1)
                                )
                        }
                        .buttonStyle(.plain)
                    }
                }
            }

            LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 8)], alignment: .leading, spacing: 8) {
                Button {
                    lines = model.server.logBox.drain()
                } label: {
                    Label("Refresh log", systemImage: "arrow.clockwise")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle())
                .help("Read the latest retained server output")

                Button {
                    if let location = model.server.logBox.location {
                        NSWorkspace.shared.activateFileViewerSelecting([location])
                    }
                } label: {
                    Label("Reveal log", systemImage: "folder")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle())
                .disabled(model.server.logBox.location == nil)
                .help("Reveal the log file in Finder")

                Button {
                    confirmClear = true
                } label: {
                    Label("Clear log", systemImage: "trash")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(SlabButtonStyle())
                .confirmationDialog("Clear server log?", isPresented: $confirmClear, titleVisibility: .visible) {
                    Button("Clear log", role: .destructive) {
                        model.server.logBox.clear()
                        lines = []
                    }
                    Button("Cancel", role: .cancel) {}
                } message: {
                    Text("This clears the retained lines and attempts to truncate the log file if available. New output can still appear.")
                }
            }

            Toggle("Follow latest output", isOn: $autoScroll)
                .toggleStyle(.switch)
                .tint(Palette.accent)
                .font(Typo.small)
                .foregroundStyle(Palette.text)
                .help("Scroll to the newest matching line as output arrives")
        }
        .padding(18)
        .background(Palette.panel)
    }

    @ViewBuilder
    private var logBody: some View {
        if lines.isEmpty {
            EmptyState(icon: "text.alignleft", title: "No output yet", message: emptyMessage)
        } else if filteredLines.isEmpty {
            EmptyState(icon: "magnifyingglass", title: "No matching lines", message: "Try a different filter or clear it to see all retained output.")
        } else {
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 3) {
                        ForEach(Array(filteredLines.enumerated()), id: \.offset) { idx, line in
                            Text(line.strippingANSIColour)
                                .font(Typo.mono)
                                .foregroundStyle(tint(for: line))
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.horizontal, 18)
                                .id(idx)
                        }
                    }
                    .padding(.vertical, 14)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .background(Palette.inset)
                .onAppear {
                    if autoScroll { scroll.scrollTo(filteredLines.count - 1, anchor: .bottom) }
                }
                .onChange(of: filteredLines) { _, updated in
                    guard autoScroll, !updated.isEmpty else { return }
                    scroll.scrollTo(updated.count - 1, anchor: .bottom)
                }
                .onChange(of: autoScroll) { _, follow in
                    guard follow, !filteredLines.isEmpty else { return }
                    scroll.scrollTo(filteredLines.count - 1, anchor: .bottom)
                }
            }
        }
    }

    private var emptyMessage: String {
        switch model.serverState {
        case .starting:
            "Waiting for server output. This view updates automatically."
        case .failed:
            "No output was captured. Check the error in Server; a missing executable can fail before logging begins."
        case .stopped:
            "Start the server to capture its stdout and stderr here."
        case .running:
            "No server output is currently retained. This view updates automatically."
        }
    }

    private func tint(for line: String) -> Color {
        let upper = line.uppercased()
        if upper.contains("ERROR") || upper.contains("FATAL") || upper.contains(" WARN") {
            return Palette.failed
        }
        if upper.contains("ORCHESTRATION_") || upper.contains("PROACTIVE_") || upper.contains("SCHEDULE_") {
            return Palette.accent
        }
        if upper.contains("READY") || upper.contains("PANEL") {
            return Palette.live
        }
        if line.hasPrefix("—") {
            return Palette.accent
        }
        return Palette.textDim
    }
}

// MARK: - ANSI

extension String {
    /// Strips SGR escape sequences while leaving the log text selectable.
    var strippingANSIColour: String {
        guard contains("\u{1B}") else { return self }
        var result = ""
        result.reserveCapacity(count)
        var iterator = self.makeIterator()
        while let character = iterator.next() {
            guard character == "\u{1B}" else {
                result.append(character)
                continue
            }
            // Consume up to the terminating letter of an SGR sequence.
            while let next = iterator.next() {
                if next.isLetter { break }
            }
        }
        return result
    }
}
