//
//  CookiesView.swift
//  Hollow
//
//  The cookies section inside a profile's detail view.
//
//  The cookie list belongs to a running browser: loading, deleting and
//  clearing require one, and the cached list is cleared when the browser
//  stops, for the same reason the fingerprint report is — showing stale data
//  for a stopped browser is the most misleading thing this section could do.
//
//  Import does not require one. A stopped profile stages the file and applies
//  it at the next launch, and the result's `staged` flag is what says so.
//
//  Import accepts both Netscape `cookies.txt` and the JSON array format.
//  The server detects the format from the content (not the extension), so
//  `.txt` with JSON inside works, and a `.json` with Netscape lines in it
//  would too.
//

import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Cookie HTTP/MCP routes are live (completion plan T3/T4).
/// Flip to false only if the backend is temporarily unavailable.
enum CookiesBackend {
    static let ready = true
}

struct CookiesView: View {
    let profileId: String
    let isRunning: Bool
    let isLoading: Bool
    let isImporting: Bool
    let cookies: [CookieItem]
    let importResult: CookieImportResult?
    let onLoad: () -> Void
    let onImport: (Data) -> Void
    let onDelete: (String, String) -> Void
    let onClear: () -> Void
    /// Returns cookie bytes for the chosen format, or `nil` on failure.
    let onExport: (CookieExportFormat) async -> Data?
    var onLaunchAndLoad: (() -> Void)? = nil

    @State private var showingFilePicker = false
    @State private var showingClearConfirm = false
    @State private var searchText = ""
    @State private var showSkipped = false
    @State private var isExporting = false
    @State private var copiedCookieKey: String? = nil

    private var filtered: [CookieItem] {
        if searchText.isEmpty { return cookies }
        let query = searchText.lowercased()
        return cookies.filter {
            $0.domain.lowercased().contains(query)
            || $0.name.lowercased().contains(query)
        }
    }

    /// Cookies grouped by domain, sorted alphabetically.
    private var grouped: [(domain: String, cookies: [CookieItem])] {
        Dictionary(grouping: filtered, by: \.domain)
            .sorted { $0.key < $1.key }
            .map { (domain: $0.key, cookies: $0.value) }
    }

    var body: some View {
        if CookiesBackend.ready {
            liveBody
        } else {
            unavailableBanner
        }
    }

    /// Static copy only — never invokes onLoad/onImport/onDelete/onClear.
    private var unavailableBanner: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Cookies")
            Card {
                HStack(spacing: 8) {
                    Image(systemName: "clock")
                        .font(.system(size: 12))
                        .foregroundStyle(Palette.textFaint)
                    Text("Cookie import/export is coming in the next build. The API routes are not available yet.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    private var liveBody: some View {
        let domainCount = Set(cookies.map(\.domain)).count
        let trailingSummary = cookies.isEmpty
            ? nil
            : "\(cookies.count) cookie\(cookies.count == 1 ? "" : "s") · \(domainCount) domain\(domainCount == 1 ? "" : "s")"
        return VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Cookies", trailing: trailingSummary)

            Card {
                VStack(alignment: .leading, spacing: 12) {
                    toolbar

                    if !cookies.isEmpty {
                        summaryBar
                    }

                    if !isRunning {
                        notRunning
                    } else if isLoading || isImporting {
                        loading
                    } else if cookies.isEmpty {
                        empty
                    } else if filtered.isEmpty {
                        noFilterMatches
                    } else {
                        cookieList
                    }

                    // Import report. A staged import has no cookies to show —
                    // the jar does not exist yet — so the banner is the only
                    // evidence the import happened at all.
                    if let result = importResult, result.staged {
                        stagedBanner
                    }
                    if let result = importResult, !result.skipped.isEmpty {
                        skippedReport(result.skipped)
                    }
                }
            }
        }
        .task(id: "\(profileId)-\(isRunning)") {
            if isRunning && cookies.isEmpty && !isLoading && !isImporting {
                onLoad()
            }
        }
    }

    private var summaryBar: some View {
        let domainCount = Set(cookies.map(\.domain)).count
        let secureCount = cookies.filter(\.secure).count
        let sessionCount = cookies.filter(\.session).count
        let httpOnlyCount = cookies.filter(\.httpOnly).count
        return HStack(spacing: 6) {
            PillBadge(text: "\(cookies.count) TOTAL", tint: Palette.accent)
            PillBadge(text: "\(domainCount) DOMAINS", tint: Palette.textDim)
            PillBadge(text: "\(secureCount) SECURE", tint: Palette.live)
            PillBadge(text: "\(httpOnlyCount) HTTPONLY", tint: Palette.accent)
            if sessionCount > 0 {
                PillBadge(text: "\(sessionCount) SESSION", tint: Palette.starting)
            }
            Spacer()
            if !searchText.isEmpty {
                Text("Showing \(filtered.count) of \(cookies.count)")
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.textDim)
            }
        }
    }

    // MARK: - Toolbar

    private var toolbar: some View {
        HStack(spacing: 8) {
            if isRunning {
                Button(action: onLoad) {
                    Label(isLoading ? "Loading…" : "Load", systemImage: "arrow.clockwise")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: cookies.isEmpty))
                .disabled(isLoading)
            } else if let onLaunchAndLoad {
                Button(action: onLaunchAndLoad) {
                    Label("Launch & Load", systemImage: "play.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
            } else {
                Button(action: onLoad) {
                    Label("Load", systemImage: "arrow.clockwise")
                }
                .buttonStyle(SlabButtonStyle())
                .disabled(true)
            }

            Button {
                showingFilePicker = true
            } label: {
                Label(isImporting ? "Importing…" : "Import", systemImage: "square.and.arrow.down")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent))
            // Not gated on `isRunning`: the server stages an import for a
            // stopped profile and applies it at the next launch.
            .disabled(isImporting)
            .fileImporter(
                isPresented: $showingFilePicker,
                allowedContentTypes: [.json, .plainText, .data],
                allowsMultipleSelection: false
            ) { result in
                guard case let .success(urls) = result, let url = urls.first else { return }
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                if let data = try? Data(contentsOf: url) {
                    onImport(data)
                }
            }

            Menu {
                Button("Export Netscape…") {
                    Task { await exportCookies(format: .netscape) }
                }
                Button("Export JSON…") {
                    Task { await exportCookies(format: .json) }
                }
            } label: {
                Label(isExporting ? "Exporting…" : "Export", systemImage: "square.and.arrow.up")
                    .slabMenuLabel(tint: Palette.accent)
            }
            .menuStyle(.borderlessButton)
            .disabled(!isRunning || isExporting || cookies.isEmpty)

            Spacer(minLength: 8)

            if !cookies.isEmpty {
                // Search field — only shown when there are cookies to search.
                HStack(spacing: 4) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 10))
                        .foregroundStyle(Palette.textFaint)
                    TextField("Filter domain or name", text: $searchText)
                        .textFieldStyle(.plain)
                        .font(Typo.mono)
                        .foregroundStyle(Palette.text)
                        .frame(maxWidth: 180)
                    if !searchText.isEmpty {
                        Button {
                            searchText = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 10))
                                .foregroundStyle(Palette.textFaint)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 7)
                .padding(.vertical, 4)
                .background(Palette.inset)
                .overlay(
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                )

                Button(action: { showingClearConfirm = true }) {
                    Label("Clear all", systemImage: "trash")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                .disabled(!isRunning)
                .confirmationDialog(
                    "Clear all cookies?",
                    isPresented: $showingClearConfirm,
                    titleVisibility: .visible
                ) {
                    Button("Clear all", role: .destructive, action: onClear)
                    Button("Cancel", role: .cancel) {}
                } message: {
                    Text("This removes every cookie from the running browser. The browser will lose all logged-in sessions.")
                }
            }
        }
    }

    // MARK: - States

    private var notRunning: some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.circle")
                .font(.system(size: 13))
                .foregroundStyle(Palette.textDim)
            Text("Launch this profile to view live browser cookies. Importing while stopped stages cookies for the next launch.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
            Spacer()
            if let onLaunchAndLoad {
                Button(action: onLaunchAndLoad) {
                    Label("Launch & Load Cookies", systemImage: "play.fill")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
            }
        }
        .padding(10)
        .background(Palette.elevated.opacity(0.45), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    private var noFilterMatches: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 12))
                .foregroundStyle(Palette.textFaint)
            Text("No cookies match “\(searchText)”.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
            Button("Clear filter") {
                searchText = ""
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent))
        }
        .padding(.vertical, 6)
    }

    /// What a staged import looks like: no jar, so no rows — say plainly that
    /// the cookies are waiting for the launch rather than missing.
    private var stagedBanner: some View {
        HStack(spacing: 8) {
            Image(systemName: "clock.arrow.circlepath")
                .font(.system(size: 12))
                .foregroundStyle(Palette.accent)
            Text("Staged for the next launch. The cookies are applied when this profile's browser starts.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
        }
    }

    private var loading: some View {
        HStack(spacing: 8) {
            ProgressView()
                .scaleEffect(0.6)
                .frame(width: 14, height: 14)
            Text(isImporting ? "Importing cookies…" : "Loading cookies…")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
        }
    }

    private var empty: some View {
        HStack(spacing: 8) {
            Image(systemName: "tray")
                .font(.system(size: 12))
                .foregroundStyle(Palette.textFaint)
            Text("No cookies. Import a cookies.txt or JSON file to get started.")
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
        }
    }

    // MARK: - Cookie list

    private var cookieList: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Header row
            HStack(spacing: 0) {
                Text("DOMAIN / NAME")
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text("VALUE")
                    .frame(width: 170, alignment: .leading)
                Text("EXPIRES")
                    .frame(width: 115, alignment: .leading)
                Text("FLAGS")
                    .frame(width: 86, alignment: .leading)
                Spacer().frame(width: 52)
            }
            .font(Typo.monoSmall)
            .tracking(0.8)
            .foregroundStyle(Palette.textFaint)
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(Palette.inset)

            Rectangle().fill(Palette.stroke).frame(height: 1)

            // Placed directly in a VStack (no nested ScrollView) because
            // ProfileDetailView already wraps the tab pane in a ScrollView;
            // a nested ScrollView + LazyVStack without minHeight collapses to 0pt.
            VStack(alignment: .leading, spacing: 0) {
                ForEach(grouped, id: \.domain) { group in
                    domainHeader(group.domain, count: group.cookies.count)
                    ForEach(Array(group.cookies.enumerated()), id: \.offset) { idx, cookie in
                        cookieRow(cookie, rowKey: "\(group.domain)#\(idx)")
                    }
                }
            }
        }
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .strokeBorder(Palette.stroke, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
    }


    @MainActor
    private func exportCookies(format: CookieExportFormat) async {
        isExporting = true
        defer { isExporting = false }
        guard let data = await onExport(format) else { return }
        let panel = NSSavePanel()
        panel.canCreateDirectories = true
        panel.isExtensionHidden = false
        panel.title = "Export cookies"
        panel.nameFieldStringValue = "cookies.\(format.fileExtension)"
        switch format {
        case .netscape:
            panel.allowedContentTypes = [.plainText]
        case .json:
            panel.allowedContentTypes = [.json]
        }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try data.write(to: url, options: .atomic)
        } catch {
            // Banner lives on AppModel; a silent write failure is still visible
            // via an empty or missing file — surface via NSAlert as last resort.
            let alert = NSAlert()
            alert.messageText = "Could not write cookies"
            alert.informativeText = error.localizedDescription
            alert.runModal()
        }
    }

    private func domainHeader(_ domain: String, count: Int) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "globe")
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(Palette.accent)
            Text(domain)
                .font(Typo.mono.weight(.semibold))
                .foregroundStyle(Palette.text)
            PillBadge(text: "\(count)", tint: Palette.accent)
            Spacer()
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(Palette.elevated.opacity(0.65))
        .overlay(alignment: .bottom) {
            Rectangle().fill(Palette.stroke).frame(height: 1)
        }
    }

    private func cookieRow(_ cookie: CookieItem, rowKey: String) -> some View {
        HStack(spacing: 0) {
            HStack(spacing: 6) {
                Text(cookie.name)
                    .font(Typo.mono)
                    .foregroundStyle(cookie.isExpired ? Palette.textFaint : Palette.text)
                    .lineLimit(1)
                    .truncationMode(.tail)
                if cookie.path != "/" {
                    Text(cookie.path)
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textFaint)
                        .lineLimit(1)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            Text(cookie.value.isEmpty ? "—" : String(cookie.value.prefix(24)) + (cookie.value.count > 24 ? "…" : ""))
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
                .lineLimit(1)
                .frame(width: 170, alignment: .leading)
                .help(cookie.value)

            Text(cookie.expiryLabel)
                .font(Typo.monoSmall)
                .foregroundStyle(cookie.isExpired ? Palette.failed : Palette.textDim)
                .lineLimit(1)
                .frame(width: 115, alignment: .leading)

            flags(for: cookie)
                .frame(width: 86, alignment: .leading)

            HStack(spacing: 4) {
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(cookie.value, forType: .string)
                    copiedCookieKey = rowKey
                } label: {
                    Image(systemName: copiedCookieKey == rowKey ? "checkmark" : "doc.on.doc")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(copiedCookieKey == rowKey ? Palette.live : Palette.textDim)
                }
                .buttonStyle(.plain)
                .frame(width: 22)
                .help("Copy cookie value")

                Button {
                    onDelete(cookie.name, cookie.domain)
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(Palette.textFaint)
                }
                .buttonStyle(.plain)
                .frame(width: 22)
                .help("Delete cookie")
            }
            .frame(width: 52, alignment: .trailing)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Palette.stroke).frame(height: 0.5)
        }
    }

    private func flags(for cookie: CookieItem) -> some View {
        HStack(spacing: 3) {
            if cookie.secure {
                flagBadge("S", color: Palette.live, help: "Secure")
            }
            if cookie.httpOnly {
                flagBadge("H", color: Palette.accent, help: "HttpOnly")
            }
            if cookie.sameSite != .unspecified {
                flagBadge(cookie.sameSite.label.prefix(1).uppercased(),
                          color: Palette.starting, help: "SameSite: \(cookie.sameSite.label)")
            }
        }
    }

    private func flagBadge(_ text: String, color: Color, help: String) -> some View {
        Text(text)
            .font(.system(size: 8, weight: .bold, design: .monospaced))
            .foregroundStyle(color)
            .padding(.horizontal, 3)
            .padding(.vertical, 1)
            .background(color.opacity(0.15))
            .clipShape(RoundedRectangle(cornerRadius: 2))
            .help(help)
    }

    // MARK: - Skipped report

    private func skippedReport(_ skipped: [SkippedCookie]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                withAnimation { showSkipped.toggle() }
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: showSkipped ? "chevron.down" : "chevron.right")
                        .font(.system(size: 8, weight: .bold))
                    Text("\(skipped.count) cookie\(skipped.count == 1 ? "" : "s") skipped")
                        .font(Typo.small)
                }
                .foregroundStyle(Palette.starting)
            }
            .buttonStyle(.plain)

            if showSkipped {
                VStack(alignment: .leading, spacing: 3) {
                    ForEach(Array(skipped.enumerated()), id: \.offset) { _, skip in
                        HStack(alignment: .top, spacing: 6) {
                            if let line = skip.line {
                                Text("L\(line)")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textFaint)
                                    .frame(width: 32, alignment: .trailing)
                            }
                            if let name = skip.name {
                                Text(name)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                                    .frame(width: 80, alignment: .leading)
                                    .lineLimit(1)
                            }
                            Text(skip.reason)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.failed)
                                .lineLimit(2)
                        }
                    }
                }
                .padding(8)
                .background(Palette.inset)
                .overlay(
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                )
            }
        }
    }
}
