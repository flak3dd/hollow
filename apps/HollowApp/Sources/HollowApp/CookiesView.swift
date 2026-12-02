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
    var inspection: CookieJarInspection? = nil
    var isGrading: Bool = false
    var onInspect: ((Data) -> Void)? = nil
    var compact: Bool = false
    var onToggleExpand: (() -> Void)? = nil

    @Environment(\.colorScheme) private var colorScheme
    @State private var showingFilePicker = false
    @State private var showingGradePicker = false
    @State private var showingClearConfirm = false
    @State private var searchText = ""
    @State private var showSkipped = false
    @State private var isExporting = false
    @State private var copiedCookieKey: String? = nil
    @State private var visibleRows = CookiesView.visibleRowLimit

    private func ink(_ tint: Color) -> Color {
        Palette.readableInk(for: tint, scheme: colorScheme)
    }

    /// Cookie rows rendered per chunk. The jar of an actively used profile
    /// easily holds hundreds to thousands of cookies, and this list lives in
    /// the tab pane's ScrollView where a plain VStack eagerly builds every
    /// row — rendering them all at once is what made the tab feel slow. The
    /// summary bar always shows the true totals, search and export see the
    /// full set, and "Show N more" reveals the next chunk.
    private static let visibleRowLimit = 100

    private var filtered: [CookieItem] {
        if searchText.isEmpty { return cookies }
        return cookies.filter {
            $0.domain.localizedCaseInsensitiveContains(searchText)
            || $0.name.localizedCaseInsensitiveContains(searchText)
            || $0.path.localizedCaseInsensitiveContains(searchText)
        }
    }

    /// Cookies grouped by domain, sorted alphabetically.
    private var grouped: [(domain: String, cookies: [CookieItem])] {
        Dictionary(grouping: filtered, by: \.domain)
            .sorted { $0.key < $1.key }
            .map { (domain: $0.key, cookies: $0.value) }
    }

    /// `grouped` truncated to `visibleRows` rows. Whole groups fit as-is; the
    /// group straddling the cut is sliced so the total never overshoots.
    private var limitedGrouped: [(domain: String, totalCount: Int, cookies: [CookieItem])] {
        var remaining = visibleRows
        var out: [(domain: String, totalCount: Int, cookies: [CookieItem])] = []
        for group in grouped {
            if remaining <= 0 { break }
            let totalCount = group.cookies.count
            if totalCount <= remaining {
                out.append((domain: group.domain, totalCount: totalCount, cookies: group.cookies))
                remaining -= totalCount
            } else {
                out.append((domain: group.domain, totalCount: totalCount, cookies: Array(group.cookies.prefix(remaining))))
                remaining = 0
            }
        }
        return out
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
                        .font(.system(.callout))
                        .foregroundStyle(Palette.textFaint)
                    Text("Cookie import/export is coming in the next build. The API routes are not available yet.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    private var liveBody: some View {
        Group {
            if compact {
                compactLiveBody
            } else {
                fullLiveBody
            }
        }
        .task(id: "\(profileId)-\(isRunning)") {
            if isRunning && cookies.isEmpty && !isLoading && !isImporting {
                onLoad()
            }
        }
        .onChange(of: profileId) { _, _ in
            searchText = ""
            showSkipped = false
            copiedCookieKey = nil
            visibleRows = Self.visibleRowLimit
        }
        .onChange(of: cookies.isEmpty) { _, isEmpty in
            if isEmpty {
                visibleRows = Self.visibleRowLimit
            }
        }
        // A new filter re-ranks which rows matter; the cap starts over so the
        // matches the user is hunting for are on screen immediately.
        .onChange(of: searchText) { _, _ in
            visibleRows = Self.visibleRowLimit
        }
    }

    private var detectedWafCookies: [CookieItem] {
        let wafNames: Set<String> = ["cf_clearance", "_abck", "datadome", "_px3", "bm_sz", "ak_bmsc"]
        return cookies.filter { wafNames.contains($0.name.lowercased()) }
    }

    private var compactLiveBody: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 6) {
                    Text("Browser cookies")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(Palette.textDim)
                    Spacer()
                    PillBadge(
                        text: isRunning ? "\(cookies.count) live" : "Stopped",
                        tint: isRunning ? Palette.live : Palette.textFaint
                    )
                    if let onToggleExpand {
                        Button(action: onToggleExpand) {
                            Image(systemName: "arrow.up.left.and.arrow.down.right")
                                .font(.system(size: 9, weight: .bold))
                                .foregroundStyle(ink(Palette.accent))
                                .frame(width: 22, height: 20)
                                .background(Palette.accent.opacity(0.12))
                                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        }
                        .buttonStyle(.plain)
                        .help("Expand to full canvas")
                    }
                }

                // WAF Clearance Badge Strip
                if !detectedWafCookies.isEmpty {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("WAF tokens")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(Palette.textFaint)
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 5) {
                                ForEach(detectedWafCookies) { c in
                                    PillBadge(text: c.name, tint: Palette.live)
                                }
                            }
                        }
                    }
                }

                toolbar
            }
            .padding(14)

            HairlineDivider()

            VStack(alignment: .leading, spacing: 10) {
                if isRunning && !isLoading && !isImporting && !cookies.isEmpty {
                    summaryBar
                }

                if isImporting {
                    loading
                } else if !isRunning {
                    notRunning
                } else if isLoading {
                    loading
                } else if cookies.isEmpty {
                    empty
                } else if filtered.isEmpty {
                    noFilterMatches
                } else {
                    cookieList
                }

                if !isImporting, let result = importResult {
                    importReport(result)
                }

                if let inspection {
                    inspectionReport(inspection)
                }
            }
            .padding(14)
        }
    }

    private var fullLiveBody: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Cookies", trailing: isRunning ? "Browser running" : "Browser stopped")

            Card {
                VStack(alignment: .leading, spacing: 14) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Browser cookies")
                            .font(Typo.title)
                            .foregroundStyle(Palette.text)
                        Text(isRunning
                             ? "View and manage the most recently loaded cookies from this running browser."
                             : "Import a file now, or launch the browser to view its cookies.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    toolbar

                    if isRunning && !isLoading && !isImporting && !cookies.isEmpty {
                        summaryBar
                    }

                    if isImporting {
                        loading
                    } else if !isRunning {
                        notRunning
                    } else if isLoading {
                        loading
                    } else if cookies.isEmpty {
                        empty
                    } else if filtered.isEmpty {
                        noFilterMatches
                    } else {
                        cookieList
                    }

                    if !isImporting, let result = importResult {
                        importReport(result)
                    }

                    if let inspection {
                        inspectionReport(inspection)
                    }
                }
            }
        }
    }

    private var summaryBar: some View {
        let domainCount = Set(cookies.map(\.domain)).count
        let secureCount = cookies.filter(\.secure).count
        let sessionCount = cookies.filter(\.session).count
        let httpOnlyCount = cookies.filter(\.httpOnly).count
        return VStack(alignment: .leading, spacing: 4) {
            Text("Last loaded: \(cookies.count) cookie\(cookies.count == 1 ? "" : "s") across \(domainCount) domain\(domainCount == 1 ? "" : "s")")
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
            Text("\(secureCount) Secure · \(httpOnlyCount) HttpOnly · \(sessionCount) session")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
            if !searchText.isEmpty {
                Text("\(filtered.count) matching cookie\(filtered.count == 1 ? "" : "s")")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
        }
    }

    // MARK: - Toolbar

    private var toolbar: some View {
        VStack(alignment: .leading, spacing: 10) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    loadButton
                    importButton
                    if onInspect != nil {
                        gradeButton
                    }
                    exportMenu
                    clearButton
                }
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        loadButton
                        importButton
                        if onInspect != nil {
                            gradeButton
                        }
                    }
                    HStack(spacing: 8) {
                        exportMenu
                        clearButton
                    }
                }
                VStack(alignment: .leading, spacing: 8) {
                    loadButton
                    importButton
                    if onInspect != nil {
                        gradeButton
                    }
                    exportMenu
                    clearButton
                }
            }
            if isRunning && !cookies.isEmpty {
                searchField
            }
        }
        .fileImporter(
            isPresented: $showingFilePicker,
            allowedContentTypes: [.json, .plainText, .data],
            allowsMultipleSelection: false
        ) { result in
            switch result {
            case let .success(urls):
                guard let url = urls.first else { return }
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                do {
                    let data = try Data(contentsOf: url)
                    onImport(data)
                } catch {
                    let alert = NSAlert()
                    alert.messageText = "Could not read cookies file"
                    alert.informativeText = error.localizedDescription
                    alert.runModal()
                }
            case let .failure(error):
                let alert = NSAlert()
                alert.messageText = "Could not open cookies file"
                alert.informativeText = error.localizedDescription
                alert.runModal()
            }
        }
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
        .fileImporter(
            isPresented: $showingGradePicker,
            allowedContentTypes: [.json, .plainText, .data],
            allowsMultipleSelection: false
        ) { result in
            if case let .success(urls) = result, let url = urls.first {
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                if let data = try? Data(contentsOf: url) {
                    onInspect?(data)
                }
            }
        }
    }

    @ViewBuilder
    private var loadButton: some View {
        if isRunning {
            Button(action: onLoad) {
                Label(isLoading ? "Loading…" : "Reload cookies", systemImage: "arrow.clockwise")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: cookies.isEmpty))
            .disabled(isLoading)
        } else if let onLaunchAndLoad {
            Button(action: onLaunchAndLoad) {
                Label("Launch & load", systemImage: "play.fill")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
        } else {
            Button(action: onLoad) {
                Label("Reload cookies", systemImage: "arrow.clockwise")
            }
            .buttonStyle(SlabButtonStyle())
            .disabled(true)
        }
    }

    private var importButton: some View {
        Button {
            showingFilePicker = true
        } label: {
            Label(isImporting ? "Importing…" : "Import file", systemImage: "square.and.arrow.down")
        }
        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
        // A stopped profile stages the file for its next launch.
        .disabled(isImporting)
    }

    private var gradeButton: some View {
        Button {
            showingGradePicker = true
        } label: {
            Label(isGrading ? "Grading…" : "Grade jar…", systemImage: "checkmark.seal")
        }
        .buttonStyle(SlabButtonStyle(tint: Palette.live))
        .disabled(isGrading || isImporting)
        .help("Inspect a Netscape or JSON cookie file before import (checks expiry, WAF tokens & TTL bursts)")
    }

    private var exportMenu: some View {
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
        .help("Export all cookies, including their values, as Netscape text or JSON.")
    }

    @ViewBuilder
    private var clearButton: some View {
        if !cookies.isEmpty {
            Button(action: { showingClearConfirm = true }) {
                Label("Clear all", systemImage: "trash")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.failed))
            .disabled(!isRunning)
        }
    }

    private var searchField: some View {
        HStack(spacing: 7) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(Palette.textDim)
                .accessibilityHidden(true)
            TextField("Search name, domain, or path", text: $searchText)
                .textFieldStyle(.plain)
                .font(Typo.body)
                .foregroundStyle(Palette.text)
                .accessibilityLabel("Search cookies by name, domain, or path")
            if !searchText.isEmpty {
                Button { searchText = "" } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(Palette.textDim)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear cookie search")
                .help("Clear search")
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(Palette.strokeStrong, lineWidth: 1))
    }

    // MARK: - States

    private var notRunning: some View {
        VStack(alignment: .leading, spacing: 4) {
            Label("Browser stopped", systemImage: "pause.circle")
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
            Text("Live cookies are unavailable while stopped. Imports are staged for the next launch.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Palette.elevated.opacity(0.45), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    private var noFilterMatches: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label("No matching cookies", systemImage: "magnifyingglass")
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
            Text("Try a different name, domain, or path.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
            Button("Clear search") { searchText = "" }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent))
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    /// Footer offering the next chunk of rows. Counted against the filtered
    /// set, so filtering by domain can surface rows the cap had hidden.
    private func chunkFooter(hidden: Int) -> some View {
        Button {
            visibleRows += Self.visibleRowLimit
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "chevron.down")
                    .font(.system(.caption2, weight: .bold))
                Text("Show \(min(hidden, Self.visibleRowLimit)) more of \(filtered.count)")
                    .font(Typo.small)
            }
            .foregroundStyle(ink(Palette.accent))
            .frame(maxWidth: .infinity)
            .padding(.vertical, 7)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .background(Palette.inset)
        .overlay(alignment: .top) {
            Rectangle().fill(Palette.stroke).frame(height: 1)
        }
    }

    private func importReport(_ result: CookieImportResult) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Label(result.staged ? "Import staged" : "Last import completed", systemImage: result.staged ? "clock" : "checkmark.circle")
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
            Text(result.staged
                 ? "This import was staged for the next launch. Reload browser cookies to check the current jar."
                 : "\(result.cookies.count) cookie\(result.cookies.count == 1 ? "" : "s") reported imported.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
            if !result.skipped.isEmpty {
                skippedReport(result.skipped)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    private func inspectionReport(_ info: CookieJarInspection) -> some View {
        let tint: Color = switch info.grade {
        case "A": Palette.live
        case "B": Palette.accent
        case "C": Palette.starting
        default: Palette.failed
        }
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text("GRADE \(info.grade)")
                    .font(.system(size: 11, weight: .bold, design: .monospaced))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(tint.opacity(0.16), in: Capsule())
                    .foregroundStyle(ink(tint))
                Text(String(format: "%.1f / 100 · %@ · %d valid (%d domains)", info.score, info.format.uppercased(), info.validCookies, info.distinctDomains))
                    .font(Typo.small.weight(.medium))
                    .foregroundStyle(Palette.text)
                Spacer()
                if let clean = info.sanitizedNetscape, !clean.isEmpty,
                   (info.expiredCount > 0 || !info.wafTokens.isEmpty) {
                    Button {
                        onImport(Data(clean.utf8))
                    } label: {
                        Label("Import Clean (Strip WAF & Expired)", systemImage: "sparkles")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
                    .disabled(isImporting)
                }
            }
            Text("\(info.persistentCookieCount) persistent · \(info.sessionCookieCount) session · \(info.expiredCount) expired · \(info.wafTokens.count) WAF clearance")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
            ForEach(info.warnings, id: \.self) { warning in
                Text("• \(warning)")
                    .font(Typo.small)
                    .foregroundStyle(ink(Palette.starting))
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .strokeBorder(tint.opacity(0.3), lineWidth: 1)
        )
    }

    private var loading: some View {
        HStack(spacing: 10) {
            ProgressView().controlSize(.small)
            VStack(alignment: .leading, spacing: 3) {
                Text(isImporting ? "Importing cookies…" : "Loading browser cookies…")
                    .font(Typo.body.weight(.medium))
                    .foregroundStyle(Palette.text)
                Text(isImporting && !isRunning ? "If accepted, the file will be staged for the next launch." : "Please wait for the browser response.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    private var empty: some View {
        VStack(alignment: .leading, spacing: 4) {
            Label("No cookies to display", systemImage: "tray")
                .font(Typo.body.weight(.medium))
                .foregroundStyle(Palette.text)
            Text("Reload to check the running browser, or import a Netscape or JSON file. Errors appear in the app’s status banner.")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Palette.inset, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    // MARK: - Cookie list

    private var cookieList: some View {
        // The enclosing profile pane owns scrolling; keep the existing chunk limit.
        VStack(alignment: .leading, spacing: 0) {
            ForEach(limitedGrouped, id: \.domain) { group in
                domainHeader(group.domain, count: group.totalCount)
                ForEach(group.cookies) { cookie in
                    cookieRow(cookie, rowKey: cookie.id)
                }
            }
            if filtered.count > visibleRows {
                chunkFooter(hidden: filtered.count - visibleRows)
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
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(domain)
                .font(Typo.mono.weight(.semibold))
                .foregroundStyle(Palette.text)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text("\(count) cookie\(count == 1 ? "" : "s")")
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(Palette.elevated.opacity(0.65))
        .overlay(alignment: .bottom) {
            Rectangle().fill(Palette.stroke).frame(height: 1)
        }
    }

    private func cookieRow(_ cookie: CookieItem, rowKey: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .top, spacing: 8) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(cookie.name.isEmpty ? "(unnamed cookie)" : cookie.name)
                        .font(Typo.mono.weight(.medium))
                        .foregroundStyle(Palette.text)
                        .textSelection(.enabled)
                    Text("Path: \(cookie.path)")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                        .textSelection(.enabled)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(cookie.value, forType: .string)
                    copiedCookieKey = rowKey
                } label: {
                    Image(systemName: copiedCookieKey == rowKey ? "checkmark" : "doc.on.doc")
                        .foregroundStyle(copiedCookieKey == rowKey ? ink(Palette.live) : Palette.textDim)
                        .frame(width: 26, height: 26)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(copiedCookieKey == rowKey ? "Copied value for \(cookie.name)" : "Copy value for \(cookie.name)")
                .help(copiedCookieKey == rowKey ? "Cookie value copied" : "Copy cookie value")

                Button {
                    onDelete(cookie.name, cookie.domain)
                } label: {
                    Image(systemName: "trash")
                        .foregroundStyle(Palette.textDim)
                        .frame(width: 26, height: 26)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Delete \(cookie.name) from \(cookie.domain)")
                .accessibilityHint("Deletes matching cookies by name and domain, including other paths.")
                .help("Delete matching name and domain, including other paths")
            }

            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text("Value")
                    .font(Typo.small.weight(.medium))
                    .foregroundStyle(Palette.textDim)
                Text(cookie.value.isEmpty ? "—" : String(cookie.value.prefix(24)) + (cookie.value.count > 24 ? "…" : ""))
                    .font(Typo.monoSmall)
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .help(cookie.value)
            }
            Text("\(cookie.isExpired ? "Expired · " : "Expires: ")\(cookie.expiryLabel)")
                .font(Typo.small)
                .foregroundStyle(cookie.isExpired ? ink(Palette.failed) : Palette.textDim)
            Text(cookieFlags(cookie))
                .font(Typo.small)
                .foregroundStyle(Palette.textDim)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Palette.stroke).frame(height: 0.5)
        }
    }

    private func cookieFlags(_ cookie: CookieItem) -> String {
        var labels: [String] = []
        if cookie.secure { labels.append("Secure") }
        if cookie.httpOnly { labels.append("HttpOnly") }
        if cookie.sameSite != .unspecified { labels.append("SameSite: \(cookie.sameSite.label)") }
        return labels.isEmpty ? "No listed flags" : labels.joined(separator: " · ")
    }

    // MARK: - Skipped report

    private func skippedReport(_ skipped: [SkippedCookie]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                withAnimation { showSkipped.toggle() }
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: showSkipped ? "chevron.down" : "chevron.right")
                        .font(.system(.caption2, weight: .bold))
                    Text("\(skipped.count) cookie\(skipped.count == 1 ? "" : "s") skipped")
                        .font(Typo.small)
                }
                .foregroundStyle(ink(Palette.starting))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(skipped.count) skipped cookies")
            .accessibilityValue(showSkipped ? "Expanded" : "Collapsed")
            .accessibilityHint("Shows reasons the import skipped cookies.")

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
                                .foregroundStyle(ink(Palette.failed))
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
