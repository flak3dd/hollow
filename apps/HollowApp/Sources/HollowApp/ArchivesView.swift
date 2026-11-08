//
//  ArchivesView.swift
//  Hollow
//
//  Import / inspect profile archives. Export lives on the profile detail
//  Advanced card; recent exports from this session appear here.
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
    @State private var busyImport = false
    @State private var busyExport = false
    @State private var exportProfileId: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            SectionLabel(text: "Archives", trailing: "unsigned")
            Text("Profile archives are not signed or notarized. Only import files you exported yourself or trust completely. Import clears proxy, identity, and persona attachments on the new profile.")
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
                .fixedSize(horizontal: false, vertical: true)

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
                    Label("Inspect…", systemImage: "doc.text.magnifyingglass")
                }
                .buttonStyle(SlabButtonStyle())
                .disabled(!model.serverState.isRunning)
            }

            if !model.profiles.isEmpty {
                VStack(alignment: .leading, spacing: 12) {
                    SectionLabel(text: "Export profile")
                    Card {
                        HStack(spacing: 10) {
                            Picker("Profile", selection: $exportProfileId) {
                                Text("Select a profile…").tag(String?.none)
                                ForEach(model.profiles) { profile in
                                    Text(model.running[profile.id] != nil ? "\(profile.name) (running)" : profile.name)
                                        .tag(String?.some(profile.id))
                                }
                            }
                            .labelsHidden()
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

                            if isTargetRunning {
                                Text("Stop the profile before exporting.")
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.textFaint)
                            }
                            Spacer(minLength: 0)
                        }
                    }
                }
            }

            if let inspectResult, let inspectPath {
                VStack(alignment: .leading, spacing: 12) {
                    SectionLabel(text: "Inspect")
                    Card {
                        VStack(alignment: .leading, spacing: 8) {
                            meta("PATH", inspectPath)
                            meta("PROFILE", inspectResult.profileName)
                            meta("SOURCE ID", inspectResult.sourceProfileId)
                            meta("VERSION", "\(inspectResult.manifestVersion)")
                            meta("FILES", "\(inspectResult.fileCount)")
                            meta("IDENTITY", inspectResult.hasIdentity ? "present in archive" : "none")
                            meta("PERSONA", inspectResult.hasPersona ? "present in archive" : "none")
                        }
                    }
                }
            }

            VStack(alignment: .leading, spacing: 12) {
                SectionLabel(text: "Recent exports", trailing: "\(model.recentArchives.count)")
                if model.recentArchives.isEmpty {
                    Text("Export from a profile’s Advanced card. Paths from this session show up here.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                } else {
                    Card {
                        VStack(alignment: .leading, spacing: 8) {
                            ForEach(Array(model.recentArchives.enumerated()), id: \.offset) { _, item in
                                HStack(spacing: 10) {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(item.path)
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.text)
                                            .lineLimit(1)
                                            .truncationMode(.middle)
                                            .textSelection(.enabled)
                                        Text("\(item.bytes) bytes · from \(item.sourceProfileId.prefix(8))…")
                                            .font(Typo.monoSmall)
                                            .foregroundStyle(Palette.textFaint)
                                    }
                                    Spacer(minLength: 4)
                                    Button("Inspect") {
                                        Task {
                                            if let view = await model.inspectArchive(path: item.path) {
                                                inspectResult = view
                                                inspectPath = item.path
                                            }
                                        }
                                    }
                                    .buttonStyle(SlabButtonStyle())
                                    Button("Reveal") {
                                        revealArchive(path: item.path)
                                    }
                                    .buttonStyle(SlabButtonStyle())
                                    .help("Reveal archive file in Finder")
                                    Button("Import") {
                                        Task {
                                            busyImport = true
                                            defer { busyImport = false }
                                            _ = await model.importArchive(path: item.path)
                                        }
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                                    .disabled(!model.serverState.isRunning || busyImport)
                                }
                            }
                        }
                    }
                }
            }

            Spacer(minLength: 0)
        }
        .padding(18)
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
        if let view = await model.inspectArchive(path: path) {
            inspectResult = view
            inspectPath = path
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
