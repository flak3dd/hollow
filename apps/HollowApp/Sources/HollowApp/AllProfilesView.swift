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
                updated: String(p.updatedAt.prefix(10))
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
}

struct AllProfilesView: View {
    @Bindable var model: AppModel
    let onOpen: (String) -> Void
    @State private var sortOrder = [KeyPathComparator(\FleetRow.name)]
    @State private var filter: FleetRow.Filter = .all
    @State private var query = ""

    private var needsFixes: Set<String> {
        Set(model.coherenceReports.filter { $0.value.band != .ready || !$0.value.auditFindings.isEmpty }.keys)
    }

    private var rows: [FleetRow] {
        var r = FleetRow.apply(filter, to: FleetRow.rows(model: model), needsFixes: needsFixes)
        let q = query.trimmingCharacters(in: .whitespaces)
        if !q.isEmpty {
            r = r.filter { $0.name.localizedCaseInsensitiveContains(q) || $0.proxy.localizedCaseInsensitiveContains(q) }
        }
        return r.sorted(using: sortOrder)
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
                SearchField(placeholder: "Filter by name or proxy", text: $query)
                    .frame(width: 240)
            }
            Picker("Show", selection: $filter) {
                ForEach(FleetRow.Filter.allCases) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .frame(maxWidth: 520)

            Table(rows, selection: selection, sortOrder: $sortOrder) {
                TableColumn("Name", value: \.name)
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
            } primaryAction: { ids in
                if let id = ids.first { onOpen(id) }
            }
            .accessibilityLabel("All profiles table")
        }
        .padding(DesignTokens.Space.xl)
    }
}
