//
//  ArchivesView.swift
//  Hollow
//
//  Import / inspect profile archives. Export also lives on the profile detail
//  Advanced card; recent exports are kept by the model.
//
//  Archives are unsigned — the copy below says so plainly.
//

import AppKit
import SwiftUI
import UniformTypeIdentifiers

struct ArchivesView: View {
    @Bindable var model: AppModel

    @State private var inspectResult: ArchiveInspectView?
    @State private var inspectPath: String?
    @State private var busyInspect = false
    @State private var inspectFailed = false
    @State private var busyImport = false
    @State private var busyExport = false
    @State private var exportProfileId: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                VStack(alignment: .leading, spacing: 7) {
                    SectionLabel(text: "Archives")
                    Text("Transfer profile data")
                        .font(Typo.title)
                        .foregroundStyle(Palette.text)
                    Text("Inspect or import a file, or export a stopped profile.")
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                }

                Card {
                    VStack(alignment: .leading, spacing: 8) {
                        Label("Trust before importing", systemImage: "exclamationmark.shield")
                            .font(Typo.value)
                            .foregroundStyle(Palette.text)
                        Text("Archives are unsigned and not notarized. Import only files you exported yourself or trust completely. Inspection shows metadata; it does not prove the file’s origin or safety.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                        Text("Import creates a new profile and clears its proxy and identity attachments. Archives can contain profile data; handle exported files accordingly.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                if !model.serverState.isRunning {
                    Text(model.serverState.isStarting
                         ? "Server starting. Archive actions will be available when it is ready."
                         : "Server unavailable. Start it to inspect, import, or export archives.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                }

                VStack(alignment: .leading, spacing: 12) {
                    SectionLabel(text: "Import or inspect")
                    HStack(spacing: 9) {
                        Button {
                            Task { await pickAndImport() }
                        } label: {
                            Label(busyImport ? "Importing…" : "Import archive…", systemImage: "square.and.arrow.down")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                        .disabled(!model.serverState.isRunning || busyImport)

                        Button {
                            Task { await pickAndInspect() }
                        } label: {
                            Label(busyInspect ? "Inspecting…" : "Inspect file…", systemImage: "doc.text.magnifyingglass")
                        }
                        .buttonStyle(SlabButtonStyle())
                        .disabled(!model.serverState.isRunning || busyInspect)
                    }
                    if busyImport {
                        Text("Import in progress. The new profile will appear when it completes.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                    }
                }

                VStack(alignment: .leading, spacing: 12) {
                    SectionLabel(text: "Export profile")
                    Card {
                        if model.profiles.isEmpty {
                            Text(model.serverState.isRunning
                                 ? "No profiles to export. Create a profile first."
                                 : "Start the server to load profiles for export.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        } else {
                            VStack(alignment: .leading, spacing: 10) {
                                Text("Choose a stopped profile. The archive is saved under Hollow’s data directory.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                                    .fixedSize(horizontal: false, vertical: true)
                                HStack(spacing: 10) {
                                    Picker("Profile", selection: $exportProfileId) {
                                        Text("Select a profile…").tag(String?.none)
                                        ForEach(model.profiles) { profile in
                                            Text(model.running[profile.id] != nil ? "\(profile.name) (running)" : profile.name)
                                                .tag(String?.some(profile.id))
                                        }
                                    }
                                    .labelsHidden()
                                    .accessibilityLabel("Profile to export")
                                    .tint(Palette.accent)
                                    .frame(maxWidth: 260)

                                    let targetId = exportProfileId ?? model.selectedProfileId
                                    let isTargetRunning = targetId.map { model.running[$0] != nil } ?? false
                                    Button {
                                        guard let id = targetId else { return }
                                        Task {
                                            busyExport = true
                                            defer { busyExport = false }
                                            _ = await model.exportArchive(profileId: id)
                                        }
                                    } label: {
                                        Label(busyExport ? "Exporting…" : "Export archive", systemImage: "archivebox")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                                    .disabled(!model.serverState.isRunning || busyExport || targetId == nil || isTargetRunning)
                                }
                                if exportProfileId == nil,
                                   let targetId = model.selectedProfileId,
                                   let target = model.profiles.first(where: { $0.id == targetId }) {
                                    Text("Using selected profile: \(target.name)")
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.textDim)
                                }
                                if let targetId = exportProfileId ?? model.selectedProfileId,
                                   model.running[targetId] != nil {
                                    Text("Stop this profile before exporting.")
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.textDim)
                                }
                            }
                        }
                    }
                }

                if busyInspect || inspectFailed || (inspectResult != nil && inspectPath != nil) {
                    VStack(alignment: .leading, spacing: 12) {
                        SectionLabel(text: "Inspection")
                        Card {
                            if busyInspect {
                                Text("Inspecting archive…")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textDim)
                            } else if inspectFailed {
                                Text("Inspection failed. Check the error message and choose another file or try again.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.failedInk)
                                    .fixedSize(horizontal: false, vertical: true)
                            } else if let inspectResult, let inspectPath {
                                VStack(alignment: .leading, spacing: 8) {
                                    Text("Metadata only — origin and safety are not verified.")
                                        .font(Typo.small)
                                        .foregroundStyle(Palette.textDim)
                                    meta("PATH", inspectPath)
                                    meta("PROFILE", inspectResult.profileName)
                                    meta("SOURCE ID", inspectResult.sourceProfileId)
                                    meta("VERSION", "\(inspectResult.manifestVersion)")
                                    meta("FILES", "\(inspectResult.fileCount)")
                                    meta("PROXY", inspectResult.proxyRequired ? "Proxy required on import (direct launch blocked)" : "Direct connection allowed")
                                    meta("IDENTITY", inspectResult.hasIdentity ? "Present in archive; attachment cleared on import" : "None in archive")
                                }
                            }
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 12) {
                    SectionLabel(text: "Recent exports", trailing: "\(model.recentArchives.count)")
                    if model.recentArchives.isEmpty {
                        Card {
                            Text("No recent exports. Export a stopped profile here or from its Advanced card.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    } else {
                        Text("Saved paths may no longer be available if files have been moved or deleted.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                        Card {
                            VStack(alignment: .leading, spacing: 14) {
                                ForEach(model.recentArchives, id: \.path) { item in
                                    VStack(alignment: .leading, spacing: 8) {
                                        Text(item.path)
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.text)
                                            .lineLimit(2)
                                            .truncationMode(.middle)
                                            .textSelection(.enabled)
                                        Text("\(item.bytes) bytes · source profile \(item.sourceProfileId.prefix(8))…")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textDim)
                                        HStack(spacing: 8) {
                                            Button("Inspect") {
                                                Task { await inspectArchive(path: item.path) }
                                            }
                                            .buttonStyle(SlabButtonStyle())
                                            .disabled(!model.serverState.isRunning || busyInspect)
                                            .accessibilityLabel("Inspect \(item.path)")

                                            Button("Reveal") {
                                                revealArchive(path: item.path)
                                            }
                                            .buttonStyle(SlabButtonStyle())
                                            .help("Reveal archive file in Finder")
                                            .accessibilityLabel("Reveal \(item.path) in Finder")

                                            Button("Import") {
                                                Task {
                                                    busyImport = true
                                                    defer { busyImport = false }
                                                    _ = await model.importArchive(path: item.path)
                                                }
                                            }
                                            .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                                            .disabled(!model.serverState.isRunning || busyImport)
                                            .accessibilityLabel("Import \(item.path)")
                                            .accessibilityHint("Creates a new profile without proxy or identity attachments")
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: 900, alignment: .leading)
            .padding(18)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .onAppear {
            if exportProfileId == nil {
                exportProfileId = model.selectedProfileId ?? model.profiles.first?.id
            }
        }
    }

    private func revealArchive(path: String) {
        let url: URL
        if path.hasPrefix("/") {
            url = URL(filePath: path)
        } else {
            url = model.server.dataRoot.appending(path: path)
        }
        NSWorkspace.shared.activateFileViewerSelecting([url])
    }

    private func meta(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(Typo.monoSmall)
                .tracking(0.8)
                .foregroundStyle(Palette.textFaint)
                .frame(width: 88, alignment: .leading)
            Text(value)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textDim)
                .textSelection(.enabled)
                .lineLimit(2)
        }
    }

    @MainActor
    private func pickAndImport() async {
        guard let path = openArchivePanel() else { return }
        busyImport = true
        defer { busyImport = false }
        _ = await model.importArchive(path: path)
    }

    @MainActor
    private func pickAndInspect() async {
        guard let path = openArchivePanel() else { return }
        await inspectArchive(path: path)
    }

    @MainActor
    private func inspectArchive(path: String) async {
        guard !busyInspect else { return }
        busyInspect = true
        inspectFailed = false
        inspectResult = nil
        inspectPath = nil
        defer { busyInspect = false }
        if let view = await model.inspectArchive(path: path) {
            inspectResult = view
            inspectPath = path
        } else {
            inspectFailed = true
        }
    }

    @MainActor
    private func openArchivePanel() -> String? {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.message = "Choose a Hollow profile archive"
        panel.allowedContentTypes = [
            .zip,
            UTType(filenameExtension: "hollow") ?? .data,
            UTType(filenameExtension: "tar") ?? .data,
            UTType(filenameExtension: "gz") ?? .data,
            .data
        ].compactMap { $0 }
        guard panel.runModal() == .OK, let url = panel.url else { return nil }
        return url.path
    }
}
