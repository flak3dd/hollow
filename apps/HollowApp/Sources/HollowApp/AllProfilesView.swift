//
//  AllProfilesView.swift
//  Hollow
//
//  Every profile in one sortable table, for fleets that outgrow the sidebar.
//  Selection here is the same multi-selection the sidebar's batch bar acts
//  on, so bulk Launch, Assign Proxy, Check and Fix work from either place.
//

import SwiftUI

struct FleetRow: Identifiable, Equatable {
    let id: String
    let name: String
    let status: String
    let statusRank: Int
    let proxy: String
    let exit: String
    let score: Int
    let scoreText: String
    let updated: String
    var folder: String = ""
    var tags: [String] = []
    var tagsText: String { tags.joined(separator: ", ") }
    /// Unfiled sorts first, then folders A–Z.
    var folderKey: String { folder.isEmpty ? "" : "1" + folder.lowercased() }

    enum Filter: String, CaseIterable, Identifiable {
        case all = "All", running = "Running", stopped = "Stopped", noProxy = "No proxy", needsFixes = "Needs fixes"
        var id: String { rawValue }
    }

    @MainActor
    static func rows(model: AppModel) -> [FleetRow] {
        model.profiles.map { p in
            let live = model.running[p.id] != nil
            let report = model.coherenceReports[p.id]
            let score = report.map { Int($0.score.rounded()) }
            return FleetRow(
                id: p.id,
                name: p.name,
                status: model.launchProgress[p.id] != nil ? "Starting" : (live ? "Running" : "Stopped"),
                statusRank: live ? 0 : 1,
                proxy: p.proxyId.flatMap { pid in model.proxies.first(where: { $0.id == pid })?.name } ?? "Direct",
                exit: live ? (model.exitRoute(profileId: p.id)?.label ?? "—") : "—",
                score: score ?? -1,
                scoreText: report.map { "\(Int($0.score.rounded())) · \($0.band.label)" } ?? "Not run",
                updated: String(p.updatedAt.prefix(10)),
                folder: p.folder ?? "",
                tags: p.tags
            )
        }
    }

    static func apply(_ filter: Filter, to rows: [FleetRow], needsFixes: Set<String>) -> [FleetRow] {
        switch filter {
        case .all: rows
        case .running: rows.filter { $0.statusRank == 0 }
        case .stopped: rows.filter { $0.statusRank != 0 }
        case .noProxy: rows.filter { $0.proxy == "Direct" }
        case .needsFixes: rows.filter { needsFixes.contains($0.id) }
        }
    }

    /// Folder filter: nil = every folder, "" = unfiled, else that folder.
    /// Tag filter: nil = any, else rows carrying that tag (case-insensitive).
    static func apply(folder: String?, tag: String?, to rows: [FleetRow]) -> [FleetRow] {
        rows.filter { row in
            (folder == nil || row.folder == folder) &&
            (tag == nil || row.tags.contains { $0.lowercased() == tag!.lowercased() })
        }
    }

    /// Group by folder: stable by folder first, keeping the chosen sort inside.
    static func groupedByFolder(_ rows: [FleetRow]) -> [FleetRow] {
        rows.enumerated()
            .sorted { $0.element.folderKey != $1.element.folderKey ? $0.element.folderKey < $1.element.folderKey : $0.offset < $1.offset }
            .map(\.element)
    }
}

struct AllProfilesView: View {
    @Bindable var model: AppModel
    let onOpen: (String) -> Void
    @State private var sortOrder = [KeyPathComparator(\FleetRow.name)]
    @State private var filter: FleetRow.Filter = .all
    @State private var query = ""
    @State private var folderFilter: String?
    @State private var tagFilter: String?
    @AppStorage("hollow.fleet.groupByFolder") private var groupByFolder = false
    @State private var newFolderFor: Set<String>?
    @State private var newFolderName = ""
    @State private var newTagFor: Set<String>?
    @State private var newTagName = ""

    private var needsFixes: Set<String> {
        Set(model.coherenceReports.filter { $0.value.band != .ready || !$0.value.auditFindings.isEmpty }.keys)
    }

    private var rows: [FleetRow] {
        var r = FleetRow.apply(filter, to: FleetRow.rows(model: model), needsFixes: needsFixes)
        r = FleetRow.apply(folder: folderFilter, tag: tagFilter, to: r)
        let q = query.trimmingCharacters(in: .whitespaces)
        if !q.isEmpty {
            r = r.filter {
                $0.name.localizedCaseInsensitiveContains(q) || $0.proxy.localizedCaseInsensitiveContains(q)
                    || $0.folder.localizedCaseInsensitiveContains(q) || $0.tagsText.localizedCaseInsensitiveContains(q)
            }
        }
        let sorted = r.sorted(using: sortOrder)
        return groupByFolder ? FleetRow.groupedByFolder(sorted) : sorted
    }

    private var selection: Binding<Set<String>> {
        Binding(
            get: { model.batchSelectedIds },
            set: { model.setBatchSelection($0, anchor: $0.first) }
        )
    }

    var body: some View {
        VStack(alignment: .leading, spacing: DesignTokens.Space.md) {
            HStack(spacing: DesignTokens.Space.md) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("All profiles").font(Typo.title).foregroundStyle(Palette.text)
                    Text("\(model.profiles.count) profiles · \(model.running.count) running · select several for bulk actions in the sidebar")
                        .font(Typo.small).foregroundStyle(Palette.textDim)
                }
                Spacer()
                SearchField(placeholder: "Filter by name, proxy, folder or tag", text: $query)
                    .frame(width: 260)
            }
            HStack(spacing: DesignTokens.Space.md) {
                Picker("Show", selection: $filter) {
                    ForEach(FleetRow.Filter.allCases) { Text($0.rawValue).tag($0) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(maxWidth: 480)
                Picker("Folder", selection: $folderFilter) {
                    Text("All folders").tag(String?.none)
                    Text("Unfiled").tag(String?.some(""))
                    let folders = ProfileOrganisation.folders(in: model.profiles)
                    if !folders.isEmpty { Divider() }
                    ForEach(folders, id: \.self) { Text($0).tag(String?.some($0)) }
                }
                .frame(maxWidth: 180)
                .accessibilityLabel("Filter by folder")
                Picker("Tag", selection: $tagFilter) {
                    Text("Any tag").tag(String?.none)
                    let tags = ProfileOrganisation.tags(in: model.profiles)
                    if !tags.isEmpty { Divider() }
                    ForEach(tags, id: \.tag) { Text("\($0.tag) (\($0.count))").tag(String?.some($0.tag)) }
                }
                .frame(maxWidth: 180)
                .accessibilityLabel("Filter by tag")
                Toggle("Group by folder", isOn: $groupByFolder)
                    .toggleStyle(.checkbox)
            }

            Table(rows, selection: selection, sortOrder: $sortOrder) {
                TableColumn("Name", value: \.name)
                TableColumn("Folder", value: \.folderKey) { row in
                    Text(row.folder.isEmpty ? "—" : row.folder)
                        .foregroundStyle(row.folder.isEmpty ? Palette.textFaint : Palette.text)
                }
                .width(min: 70, ideal: 110)
                TableColumn("Tags", value: \.tagsText) { row in
                    Text(row.tagsText.isEmpty ? "—" : row.tagsText)
                        .foregroundStyle(row.tags.isEmpty ? Palette.textFaint : Palette.textDim)
                        .lineLimit(1)
                        .help(row.tagsText)
                }
                .width(min: 70, ideal: 140)
                TableColumn("Status", value: \.statusRank) { row in
                    Text(row.status).foregroundStyle(row.statusRank == 0 ? Palette.live : Palette.textDim)
                }
                .width(min: 70, ideal: 80)
                TableColumn("Proxy", value: \.proxy)
                TableColumn("Exit IP", value: \.exit)
                TableColumn("Setup check", value: \.score) { row in Text(row.scoreText) }
                    .width(min: 90, ideal: 120)
                TableColumn("Updated", value: \.updated)
                    .width(min: 80, ideal: 90)
            }
            .contextMenu(forSelectionType: String.self) { ids in
                if ids.count == 1, let id = ids.first {
                    Button("Open") { onOpen(id) }
                }
                Button("Launch") { Task { await model.launchProfiles(ids: ids) } }
                Button("Stop") { Task { await model.stopProfiles(ids: ids) } }
                Button("Run Setup Check") { Task { await model.auditProfiles(ids: ids) } }
                Button("Apply All Fixes") { Task { await model.fixProfiles(ids: ids) } }
                Divider()
                Menu("Move to Folder") {
                    Button("Unfiled") { Task { await model.moveProfiles(ids, toFolder: nil) } }
                    let folders = ProfileOrganisation.folders(in: model.profiles)
                    if !folders.isEmpty { Divider() }
                    ForEach(folders, id: \.self) { f in
                        Button(f) { Task { await model.moveProfiles(ids, toFolder: f) } }
                    }
                    Divider()
                    Button("New Folder…") { newFolderName = ""; newFolderFor = ids }
                }
                Menu("Tags") {
                    ForEach(ProfileOrganisation.tags(in: model.profiles), id: \.tag) { t in
                        let allHave = ids.allSatisfy { id in
                            model.profiles.first { $0.id == id }?.tags.contains { $0.lowercased() == t.tag.lowercased() } ?? false
                        }
                        Button(allHave ? "Remove \(t.tag)" : "Add \(t.tag)") {
                            Task { await model.setTag(t.tag, on: ids, present: !allHave) }
                        }
                    }
                    Divider()
                    Button("New Tag…") { newTagName = ""; newTagFor = ids }
                }
            } primaryAction: { ids in
                if let id = ids.first { onOpen(id) }
            }
            .accessibilityLabel("All profiles table")
        }
        .padding(DesignTokens.Space.xl)
        .alert("New folder", isPresented: Binding(get: { newFolderFor != nil }, set: { if !$0 { newFolderFor = nil } })) {
            TextField("Folder name", text: $newFolderName)
            Button("Move") {
                if let ids = newFolderFor { Task { await model.moveProfiles(ids, toFolder: newFolderName) } }
                newFolderFor = nil
            }
            Button("Cancel", role: .cancel) { newFolderFor = nil }
        }
        .alert("New tag", isPresented: Binding(get: { newTagFor != nil }, set: { if !$0 { newTagFor = nil } })) {
            TextField("Tag", text: $newTagName)
            Button("Add") {
                if let ids = newTagFor { Task { await model.setTag(newTagName, on: ids, present: true) } }
                newTagFor = nil
            }
            Button("Cancel", role: .cancel) { newTagFor = nil }
        }
    }
}
