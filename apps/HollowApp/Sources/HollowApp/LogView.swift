//
//  LogView.swift
//  Hollow
//
//  The server's own stdout and stderr, which is where a failed launch is
//  actually explained. Without it a launch failure is a shrug in a banner.
//

import SwiftUI

struct LogView: View {
    @Bindable var model: AppModel
    @State private var lines: [String] = []
    @State private var autoScroll = true
    @State private var filter = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            Rectangle().fill(Palette.stroke).frame(height: 1)
            body_
        }
        .task {
            // Poll rather than observe: the log is written on a pipe thread, and
            // a timer keeps the pipe's read handler free of actor hops.
            while !Task.isCancelled {
                lines = model.server.logBox.drain()
                try? await Task.sleep(for: .milliseconds(700))
            }
        }
    }

    private var filteredLines: [String] {
        let q = filter.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return lines }
        return lines.filter { $0.localizedCaseInsensitiveContains(q) }
    }

    // MARK: - Header

    private var header: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    SectionLabel(
                        text: "Server log",
                        trailing: filter.isEmpty
                            ? "\(lines.count) lines"
                            : "\(filteredLines.count)/\(lines.count)"
                    )
                    if let location = model.server.logBox.location {
                        Text(location.path)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                            .lineLimit(1)
                            .truncationMode(.head)
                    }
                }
                Spacer()
                Button {
                    lines = model.server.logBox.drain()
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .buttonStyle(SlabButtonStyle())
                Button {
                    if let location = model.server.logBox.location {
                        NSWorkspace.shared.activateFileViewerSelecting([location])
                    }
                } label: {
                    Label("Reveal", systemImage: "folder")
                }
                .buttonStyle(SlabButtonStyle())
                .disabled(model.server.logBox.location == nil)
                .help("Reveal log file in Finder")
                Button {
                    model.server.logBox.clear()
                    lines = []
                } label: {
                    Label("Clear", systemImage: "trash")
                }
                .buttonStyle(SlabButtonStyle())
            }
            SearchField(placeholder: "Filter log", text: $filter)
                .accessibilityLabel("Filter log")
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 11)
        .background(Palette.panel)
    }

    // MARK: - Body

    @ViewBuilder
    private var body_: some View {
        if lines.isEmpty {
            EmptyState(
                icon: "text.alignleft",
                title: "No output yet",
                message: "The server's stdout and stderr appear here, and are also written to server.log."
            )
        } else if filteredLines.isEmpty {
            EmptyState(
                icon: "magnifyingglass",
                title: "No matches",
                message: "Nothing in the log matches this filter."
            )
        } else {
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 1) {
                        ForEach(Array(filteredLines.enumerated()), id: \.offset) { idx, line in
                            Text(line.strippingANSIColour)
                                .font(Typo.monoSmall)
                                .foregroundStyle(tint(for: line))
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.horizontal, 18)
                                .id(idx)
                        }
                    }
                    .padding(.vertical, 10)
                    .background(Palette.inset)
                }
                .onChange(of: filteredLines.count) {
                    guard autoScroll, !filteredLines.isEmpty else { return }
                    scroll.scrollTo(filteredLines.count - 1, anchor: .bottom)
                }
            }
        }
    }

    /// Levels and warnings are the lines worth noticing, so they are coloured
    /// rather than left for the user to find by reading.
    private func tint(for line: String) -> Color {
        let upper = line.uppercased()
        if upper.contains("ERROR") || upper.contains("FATAL") || upper.contains(" WARN") {
            return Palette.failed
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
    /// Strips SGR escape sequences.
    ///
    /// The server's tracing output is coloured, and those escapes arrive as
    /// literal bytes in the pipe. Showing them raw turns the log into noise, so
    /// they are dropped and the level is re-signalled by colour instead.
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
