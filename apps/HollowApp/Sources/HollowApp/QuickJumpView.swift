//
//  QuickJumpView.swift
//  Hollow
//
//  ⌘K: type a few letters, press Return. Profiles, screens and a handful of
//  actions in one list, so a keyboard user never has to hunt the sidebar.
//

import SwiftUI

struct QuickJumpItem: Identifiable, Equatable {
    enum Kind: Equatable { case profile, screen, action }
    let id: String
    let title: String
    let subtitle: String
    let icon: String
    let kind: Kind
}

enum QuickJump {
    /// Matching is a case-insensitive "contains" on title or subtitle, with
    /// prefix matches first so "ber" finds "Berlin" before "Uber".
    static func filter(_ items: [QuickJumpItem], query: String) -> [QuickJumpItem] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return items }
        let hits = items.filter {
            $0.title.lowercased().contains(q) || $0.subtitle.lowercased().contains(q)
        }
        return hits.sorted { a, b in
            let ap = a.title.lowercased().hasPrefix(q), bp = b.title.lowercased().hasPrefix(q)
            if ap != bp { return ap }
            return false
        }
    }
}

struct QuickJumpView: View {
    @Bindable var model: AppModel
    let onPick: (QuickJumpItem) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var highlighted = 0
    @FocusState private var fieldFocused: Bool

    private var allItems: [QuickJumpItem] {
        var items: [QuickJumpItem] = model.profiles.map { p in
            let live = model.running[p.id] != nil
            return QuickJumpItem(id: "profile:\(p.id)", title: p.name, subtitle: live ? "Profile · running" : "Profile", icon: "person.crop.square", kind: .profile)
        }
        items += [
            QuickJumpItem(id: "nav:overview", title: "Overview", subtitle: "Screen", icon: "square.grid.2x2", kind: .screen),
            QuickJumpItem(id: "nav:profiles", title: "All profiles", subtitle: "Screen · table", icon: "tablecells", kind: .screen),
            QuickJumpItem(id: "nav:agents", title: "Agents", subtitle: "Screen · AI and MCP", icon: "brain.head.profile", kind: .screen),
            QuickJumpItem(id: "nav:proxies", title: "Proxies", subtitle: "Screen", icon: "network", kind: .screen),
            QuickJumpItem(id: "nav:identities", title: "Identities", subtitle: "Screen", icon: "globe", kind: .screen),
            QuickJumpItem(id: "nav:archives", title: "Archives", subtitle: "Screen", icon: "archivebox", kind: .screen),
            QuickJumpItem(id: "nav:server", title: "Server", subtitle: "Screen", icon: "server.rack", kind: .screen),
            QuickJumpItem(id: "nav:log", title: "Server log", subtitle: "Screen", icon: "text.alignleft", kind: .screen),
            QuickJumpItem(id: "nav:help", title: "Help", subtitle: "Screen", icon: "questionmark.circle", kind: .screen),
            QuickJumpItem(id: "action:new", title: "New profile", subtitle: "Action · ⌘N", icon: "plus", kind: .action),
            QuickJumpItem(id: "action:refresh", title: "Refresh", subtitle: "Action · ⌘R", icon: "arrow.clockwise", kind: .action),
        ]
        return items
    }

    private var results: [QuickJumpItem] { QuickJump.filter(allItems, query: query) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: "magnifyingglass").foregroundStyle(Palette.textFaint)
                TextField("Jump to a profile, screen or action", text: $query)
                    .textFieldStyle(.plain)
                    .font(Typo.title)
                    .focused($fieldFocused)
                    .onSubmit(pickHighlighted)
                    .accessibilityLabel("Quick jump search")
            }
            .padding(14)
            Rectangle().fill(Palette.stroke).frame(height: 1)
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 2) {
                        ForEach(Array(results.enumerated()), id: \.element.id) { index, item in
                            Button { onPick(item); dismiss() } label: {
                                HStack(spacing: 10) {
                                    Image(systemName: item.icon)
                                        .frame(width: 20)
                                        .foregroundStyle(Palette.textDim)
                                    Text(item.title).font(Typo.body).foregroundStyle(Palette.text)
                                    Spacer(minLength: 8)
                                    Text(item.subtitle).font(Typo.small).foregroundStyle(Palette.textFaint)
                                }
                                .padding(.horizontal, 12)
                                .padding(.vertical, 7)
                                .background(index == highlighted ? Palette.accent.opacity(DesignTokens.Opacity.tintStrong) : Color.clear)
                                .clipShape(RoundedRectangle(cornerRadius: DesignTokens.Radius.md, style: .continuous))
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .id(index)
                            .accessibilityAddTraits(index == highlighted ? .isSelected : [])
                        }
                        if results.isEmpty {
                            Text("Nothing matches “\(query)”")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .padding(12)
                        }
                    }
                    .padding(8)
                }
                .onChange(of: highlighted) { _, i in proxy.scrollTo(i) }
            }
            .frame(height: 320)
        }
        .frame(width: 560)
        .background(Palette.panel)
        .onAppear { fieldFocused = true }
        .onChange(of: query) { _, _ in highlighted = 0 }
        .onKeyPress(.downArrow) { highlighted = min(highlighted + 1, max(results.count - 1, 0)); return .handled }
        .onKeyPress(.upArrow) { highlighted = max(highlighted - 1, 0); return .handled }
        .onExitCommand { dismiss() }
    }

    private func pickHighlighted() {
        guard results.indices.contains(highlighted) else { return }
        onPick(results[highlighted])
        dismiss()
    }
}
