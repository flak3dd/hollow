//
//  WorkspaceOverview.swift
//  Hollow
//
//  Calm All Profiles overview:
//  - Spacious centered container (maxWidth: 920pt, 32pt padding)
//  - Clean header ("Profiles" + quiet count on left; Search + "+ New Profile" on right)
//  - Clean 2-column profile cards (status dot + name + quiet status, 1 metadata line, Open + Launch/Stop)
//  - Floating quiet batch pill ONLY when >= 1 profile is selected
//

import AppKit
import SwiftUI

private enum ProfileOverviewFilter: String, CaseIterable, Identifiable {
    case all = "All"
    case running = "Running"
    case needsFix = "Needs fix"
    case macos = "macOS"
    case windows = "Windows"
    case android = "Android"

    var id: String { rawValue }
}

struct WorkspaceOverview: View {
    @Bindable var model: AppModel
    let onNavigate: (NavItem) -> Void
    var onRequestBatchDelete: (() -> Void)? = nil
    var onRequestStopAll: (() -> Void)? = nil

    @State private var filter: ProfileOverviewFilter = .all
    @State private var searchQuery: String = ""
    @State private var folderFilter: String? = nil
    @State private var tagFilter: String? = nil
    @AppStorage("hollow.fleet.groupByFolder") private var groupByFolder = false
    @State private var newFolderFor: Set<String>? = nil
    @State private var newFolderName = ""
    @State private var newTagFor: Set<String>? = nil
    @State private var newTagName = ""
    @State private var showBatchPrompt = false
    @State private var batchMissionPrompt: String = ""
    @State private var isDispatchingBatch = false

    @AppStorage(HollowPrefs.defaultLaunchThemed) private var defaultLaunchThemed = false
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        ZStack(alignment: .bottom) {
            if !model.serverState.isRunning {
                offlineStage
            } else if model.workspaceDataState == .failed {
                syncFailedStage
            } else if model.workspaceDataState != .loaded {
                loadingStage
            } else if model.profiles.isEmpty {
                emptyStage
            } else {
                populatedStage
            }

            // Floating quiet batch bar ONLY appears when >= 1 profile is checked
            if model.serverState.isRunning && !model.batchSelectedIds.isEmpty {
                floatingBatchBar
                    .padding(.bottom, 22)
                    .padding(.horizontal, 28)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.base)
        .accessibilityLabel("All Profiles")
        .alert("New folder", isPresented: Binding(get: { newFolderFor != nil }, set: { if !$0 { newFolderFor = nil } })) {
            TextField("Folder name", text: $newFolderName)
            Button("Move") {
                if let ids = newFolderFor {
                    let name = newFolderName
                    Task { await model.moveProfiles(ids, toFolder: name) }
                }
                newFolderFor = nil
            }
            Button("Cancel", role: .cancel) { newFolderFor = nil }
        }
        .alert("New tag", isPresented: Binding(get: { newTagFor != nil }, set: { if !$0 { newTagFor = nil } })) {
            TextField("Tag", text: $newTagName)
            Button("Add") {
                if let ids = newTagFor {
                    let name = newTagName
                    Task { await model.setTag(name, on: ids, present: true) }
                }
                newTagFor = nil
            }
            Button("Cancel", role: .cancel) { newTagFor = nil }
        }
    }

    // MARK: - Filtering

    private var filteredProfiles: [Profile] {
        let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let statusFiltered = model.profiles.filter { profile in
            switch filter {
            case .all:
                return true
            case .running:
                return model.running[profile.id] != nil
            case .needsFix:
                let b = model.coherenceReports[profile.id]?.band
                return b == .veto || b == .caution
            case .macos:
                return osName(for: profile) == "macOS"
            case .windows:
                return osName(for: profile) == "Windows 11"
            case .android:
                return osName(for: profile) == "Android"
            }
        }
        let orgFiltered = ProfileOrganisation.apply(folder: folderFilter, tag: tagFilter, to: statusFiltered)
        guard !q.isEmpty else { return orgFiltered }
        return orgFiltered.filter { profile in
            let proxyName = profile.proxyId.flatMap { pid in model.proxies.first(where: { $0.id == pid })?.name } ?? ""
            let searchable = [
                profile.name,
                osName(for: profile),
                proxyName,
                profile.observedEgressIp ?? "",
                profile.folder ?? "",
            ] + profile.tags
            return searchable.contains { $0.lowercased().contains(q) }
        }
    }

    // MARK: - Populated Calm Profiles Grid

    private var populatedStage: some View {
        let visible = filteredProfiles
        let cols = [
            GridItem(.flexible(minimum: 280), spacing: 14),
            GridItem(.flexible(minimum: 280), spacing: 14),
        ]

        return ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 20) {
                // Header Row
                HStack(alignment: .center, spacing: 14) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Profiles")
                            .font(.system(size: 24, weight: .semibold))
                            .foregroundStyle(Palette.text)

                        Text(subtitleCountLine)
                            .font(.system(size: 13))
                            .foregroundStyle(Palette.textDim)
                    }

                    Spacer(minLength: 12)
                        .frame(height: 36)
                        .contentShape(Rectangle())
                        .modifier(TitlebarDragModifier())

                    HStack(spacing: 10) {
                        HStack(spacing: 7) {
                            Image(systemName: "magnifyingglass")
                                .font(.system(size: 11.5))
                                .foregroundStyle(Palette.textFaint)
                            TextField("Search profiles…", text: $searchQuery)
                                .textFieldStyle(.plain)
                                .font(.system(size: 13))
                                .foregroundStyle(Palette.text)
                            if !searchQuery.isEmpty {
                                Button { searchQuery = "" } label: {
                                    Image(systemName: "xmark.circle.fill")
                                        .font(.system(size: 11))
                                        .foregroundStyle(Palette.textFaint)
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(.horizontal, 11)
                        .frame(width: 196, height: 34)
                        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.surface))
                        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))

                        Button {
                            model.requestCreateProfile()
                        } label: {
                            HStack(spacing: 5) {
                                Image(systemName: "plus")
                                    .font(.system(size: 11.5, weight: .semibold))
                                Text("New Profile")
                                    .font(.system(size: 13, weight: .semibold))
                            }
                            .foregroundStyle(Palette.contrastingInk(on: Palette.accent, scheme: colorScheme))
                            .padding(.horizontal, 14)
                            .frame(height: 34)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.accent))
                        }
                        .buttonStyle(.plain)
                        .help("Create profile (⌘N)")
                    }
                    .fixedSize(horizontal: true, vertical: false)
                }

                // Quiet unboxed filter row
                HStack(spacing: 16) {
                    ForEach(ProfileOverviewFilter.allCases) { item in
                        let selected = filter == item
                        Button {
                            filter = item
                        } label: {
                            Text(item.rawValue)
                                .font(.system(size: 13, weight: selected ? .semibold : .regular))
                                .foregroundStyle(selected ? Palette.text : Palette.textFaint)
                        }
                        .buttonStyle(.plain)
                    }

                    let folders = ProfileOrganisation.folders(in: model.profiles)
                    let allTags = ProfileOrganisation.tags(in: model.profiles)
                    if !folders.isEmpty || folderFilter != nil {
                        Menu {
                            Button("All folders") { folderFilter = nil }
                            Button("Unfiled") { folderFilter = "" }
                            if !folders.isEmpty { Divider() }
                            ForEach(folders, id: \.self) { f in
                                Button(f) { folderFilter = f }
                            }
                            if !folders.isEmpty {
                                Divider()
                                Toggle("Group by folder", isOn: $groupByFolder)
                            }
                        } label: {
                            HStack(spacing: 4) {
                                Image(systemName: "folder")
                                    .font(.system(size: 11, weight: .medium))
                                Text(folderFilter == nil ? "Folder" : (folderFilter?.isEmpty == true ? "Unfiled" : folderFilter!))
                                    .font(.system(size: 12.5, weight: folderFilter == nil ? .regular : .semibold))
                            }
                            .foregroundStyle(folderFilter == nil ? Palette.textFaint : Palette.text)
                        }
                        .menuStyle(.borderlessButton)
                        .fixedSize()
                        .accessibilityLabel("Filter by folder")
                    }

                    if !allTags.isEmpty || tagFilter != nil {
                        Menu {
                            Button("Any tag") { tagFilter = nil }
                            if !allTags.isEmpty { Divider() }
                            ForEach(allTags, id: \.tag) { t in
                                Button("\(t.tag) (\(t.count))") { tagFilter = t.tag }
                            }
                        } label: {
                            HStack(spacing: 4) {
                                Image(systemName: "tag")
                                    .font(.system(size: 11, weight: .medium))
                                Text(tagFilter ?? "Tags")
                                    .font(.system(size: 12.5, weight: tagFilter == nil ? .regular : .semibold))
                            }
                            .foregroundStyle(tagFilter == nil ? Palette.textFaint : Palette.text)
                        }
                        .menuStyle(.borderlessButton)
                        .fixedSize()
                        .accessibilityLabel("Filter by tag")
                    }

                    Spacer()

                    if model.running.count >= 2 {
                        Button("Stop all") {
                            if let onRequestStopAll {
                                onRequestStopAll()
                            } else {
                                Task { await model.stopAllLiveBrowsers() }
                            }
                        }
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(Palette.readableInk(for: Palette.failed, scheme: colorScheme))
                        .buttonStyle(.plain)
                    }
                }

                if visible.isEmpty {
                    VStack(spacing: 10) {
                        Text("No matching profiles")
                            .font(.system(size: 15, weight: .semibold))
                            .foregroundStyle(Palette.text)
                        Button("Clear filter") {
                            filter = .all
                            folderFilter = nil
                            tagFilter = nil
                            searchQuery = ""
                        }
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(Palette.readableInk(for: Palette.accent, scheme: colorScheme))
                        .buttonStyle(.plain)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 56)
                } else {
                    let groups = ProfileOrganisation.grouped(visible)
                    let showGroups = groupByFolder && groups.contains { $0.folder != nil }
                    if showGroups {
                        VStack(alignment: .leading, spacing: 18) {
                            ForEach(groups) { group in
                                VStack(alignment: .leading, spacing: 10) {
                                    HStack(spacing: 6) {
                                        Image(systemName: group.folder == nil ? "tray" : "folder")
                                            .font(.system(size: 11, weight: .semibold))
                                        Text(group.title)
                                            .font(.system(size: 13, weight: .semibold))
                                        Text("\(group.profiles.count)")
                                            .font(.system(size: 12))
                                            .foregroundStyle(Palette.textFaint)
                                    }
                                    .foregroundStyle(Palette.textDim)

                                    LazyVGrid(columns: cols, alignment: .leading, spacing: 14) {
                                        ForEach(group.profiles) { profile in
                                            calmProfileCard(profile)
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        LazyVGrid(columns: cols, alignment: .leading, spacing: 14) {
                            ForEach(visible) { profile in
                                calmProfileCard(profile)
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: 920, alignment: .leading)
            .padding(.horizontal, 32)
            .padding(.top, 28)
            .padding(.bottom, model.batchSelectedIds.isEmpty ? 32 : 92)
            .frame(maxWidth: .infinity, alignment: .center)
        }
    }

    private func calmProfileCard(_ profile: Profile) -> some View {
        let isRunning = model.running[profile.id] != nil
        let isBusy = model.busy.contains(profile.id)
        let isSelected = model.batchSelectedIds.contains(profile.id)
        let proxy = profile.proxyId.flatMap { pid in model.proxies.first(where: { $0.id == pid }) }
        let coherence = model.coherenceReports[profile.id]
        let isVeto = coherence?.band == .veto

        let liveInk = Palette.readableInk(for: Palette.live, scheme: colorScheme)
        let failedInk = Palette.readableInk(for: Palette.failed, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        let dotColor: Color = {
            if isBusy { return Palette.starting }
            if isRunning { return Palette.live }
            if isVeto { return Palette.failed }
            return Palette.textFaint.opacity(0.45)
        }()

        let metadataLine: String = {
            var parts: [String] = []
            if let folder = profile.folder, !folder.isEmpty {
                parts.append(folder)
            }
            if let proxy {
                parts.append(proxy.name)
                if let cc = proxy.expectedCountry, !cc.isEmpty {
                    parts.append(cc.uppercased())
                }
            } else {
                parts.append(profile.proxyRequired ? "Proxy required" : "Direct")
            }
            parts.append(osName(for: profile))
            if !profile.tags.isEmpty {
                parts.append(profile.tags.joined(separator: ", "))
            }
            return parts.joined(separator: " · ")
        }()

        return VStack(alignment: .leading, spacing: 10) {
            // Top: checkbox + status dot + Profile Name + quiet status word
            HStack(spacing: 9) {
                Button {
                    model.toggleBatchSelection(id: profile.id)
                } label: {
                    Image(systemName: isSelected ? "checkmark.square.fill" : "square")
                        .font(.system(size: 13.5, weight: .medium))
                        .foregroundStyle(isSelected ? accentInk : Palette.textFaint.opacity(0.6))
                }
                .buttonStyle(.plain)
                .help(isSelected ? "Deselect profile" : "Select profile")

                StatusDot(color: dotColor, size: 7.5, glow: isRunning)

                Button {
                    model.inspectorOpen = false
                    onNavigate(.profile(profile.id))
                } label: {
                    Text(profile.name)
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
                .buttonStyle(.plain)

                Spacer(minLength: 6)

                let deleteDisabled = isBusy || !model.serverState.isRunning
                Button {
                    model.requestDeleteProfile(id: profile.id)
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "trash")
                            .font(.system(size: 11, weight: .medium))
                        Text("Delete")
                            .font(.system(size: 12.5, weight: .medium))
                    }
                    .foregroundStyle(failedInk)
                    .padding(.horizontal, 11)
                    .frame(height: 30)
                    .background(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .fill(Palette.failed.opacity(colorScheme == .light ? 0.10 : 0.13))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .strokeBorder(Palette.failed.opacity(0.28), lineWidth: 1)
                    )
                    .opacity(deleteDisabled ? 0.45 : 1.0)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(deleteDisabled)
                .help("Delete \(profile.name)")
                .accessibilityLabel("Delete \(profile.name)")

                if isRunning {
                    Text("Running")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(liveInk)
                } else if isVeto {
                    Text("Needs fix")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(failedInk)
                } else {
                    Text("Idle")
                        .font(.system(size: 12))
                        .foregroundStyle(Palette.textFaint)
                }
            }

            // Middle: ONE calm metadata line (flush with card edge & Open button)
            Text(metadataLine)
                .font(.system(size: 13))
                .foregroundStyle(Palette.textDim)
                .lineLimit(1)
                .truncationMode(.tail)

            // Bottom: Open + optional Auto-fix + Launch/Stop
            HStack(spacing: 10) {
                Button {
                    model.inspectorOpen = false
                    onNavigate(.profile(profile.id))
                } label: {
                    Text("Open")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, 12)
                        .frame(height: 30)
                        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))
                        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Palette.stroke, lineWidth: 1))
                }
                .buttonStyle(.plain)

                if isVeto {
                    Button {
                        Task { _ = await model.fixCoherence(profileId: profile.id) }
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "wand.and.stars")
                                .font(.system(size: 10.5, weight: .semibold))
                            Text(model.fixingCoherence.contains(profile.id) ? "Fixing…" : "Auto-fix")
                                .font(.system(size: 12.5, weight: .medium))
                        }
                        .foregroundStyle(accentInk)
                    }
                    .buttonStyle(.plain)
                    .disabled(model.fixingCoherence.contains(profile.id))
                }

                Spacer(minLength: 6)

                let deleteDisabled = isBusy || !model.serverState.isRunning
                Button {
                    model.requestDeleteProfile(id: profile.id)
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "trash")
                            .font(.system(size: 11, weight: .medium))
                        Text("Delete")
                            .font(.system(size: 12.5, weight: .medium))
                    }
                    .foregroundStyle(failedInk)
                    .padding(.horizontal, 11)
                    .frame(height: 30)
                    .background(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .fill(Palette.failed.opacity(colorScheme == .light ? 0.10 : 0.13))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .strokeBorder(Palette.failed.opacity(0.28), lineWidth: 1)
                    )
                    .opacity(deleteDisabled ? 0.45 : 1.0)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(deleteDisabled)
                .help("Delete \(profile.name)")
                .accessibilityLabel("Delete \(profile.name)")

                if isRunning {
                    Button {
                        Task { await model.stop(profileId: profile.id) }
                    } label: {
                        Text("Stop")
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(failedInk)
                            .padding(.horizontal, 13)
                            .frame(height: 30)
                            .background(
                                RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    .fill(Palette.failed.opacity(colorScheme == .light ? 0.12 : 0.15))
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    .strokeBorder(Palette.failed.opacity(0.32), lineWidth: 1)
                            )
                    }
                    .buttonStyle(.plain)
                    .disabled(isBusy)
                } else {
                    Button {
                        Task { await model.launch(profileId: profile.id, themed: defaultLaunchThemed) }
                    } label: {
                        Text("Launch")
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(Palette.contrastingInk(on: Palette.live, scheme: colorScheme))
                            .padding(.horizontal, 14)
                            .frame(height: 30)
                            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.live))
                            .opacity((isBusy || !model.serverState.isRunning) ? 0.45 : 1.0)
                    }
                    .buttonStyle(.plain)
                    .disabled(isBusy || !model.serverState.isRunning)
                }
            }
            .padding(.top, 4)
        }
        .padding(18)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Palette.surface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(isSelected ? Palette.accent : Palette.stroke, lineWidth: isSelected ? 1.5 : 1)
        )
        .contextMenu {
            organiseMenus([profile.id])
            Divider()
            Button("Clone Profile") {
                Task { await model.duplicateProfile(id: profile.id) }
            }
            .disabled(!model.serverState.isRunning || isBusy)
            Button("Export Archive") {
                Task { _ = await model.exportArchive(profileId: profile.id) }
            }
            .disabled(!model.serverState.isRunning || isRunning || isBusy)
            Divider()
            Button("Delete Profile…", role: .destructive) {
                model.requestDeleteProfile(id: profile.id)
            }
            .disabled(!model.serverState.isRunning || isBusy)
        }
    }

    @ViewBuilder
    private func organiseMenus(_ ids: Set<String>) -> some View {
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
    }

    // MARK: - Quiet Floating Batch Pill (Only when >= 1 profile selected)

    private var floatingBatchBar: some View {
        let selectedIds = model.batchSelectedIds
        let count = selectedIds.count
        let liveCount = selectedIds.filter { model.running[$0] != nil }.count
        let failedInk = Palette.readableInk(for: Palette.failed, scheme: colorScheme)
        let accentInk = Palette.readableInk(for: Palette.accent, scheme: colorScheme)

        return VStack(spacing: 10) {
            if showBatchPrompt {
                HStack(spacing: 8) {
                    TextField("Task for \(count) selected profile\(count == 1 ? "" : "s")…", text: $batchMissionPrompt)
                        .textFieldStyle(.plain)
                        .font(.system(size: 13))
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, 10)
                        .frame(height: 30)
                        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.inset))

                    Button(isDispatchingBatch ? "Running…" : "Send") {
                        let p = batchMissionPrompt
                        guard !p.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
                        isDispatchingBatch = true
                        Task {
                            await model.dispatchBatchMission(ids: selectedIds, prompt: p)
                            batchMissionPrompt = ""
                            isDispatchingBatch = false
                            showBatchPrompt = false
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                    .disabled(batchMissionPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || isDispatchingBatch)
                }
            }

            HStack(spacing: 12) {
                Text("\(count) selected")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Palette.text)

                Text("·").foregroundStyle(Palette.textFaint)

                Button("Launch") {
                    Task { await model.launchProfiles(ids: selectedIds, themed: defaultLaunchThemed) }
                }
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(Palette.readableInk(for: Palette.live, scheme: colorScheme))
                .buttonStyle(.plain)

                Button("Stop") {
                    Task { await model.stopProfiles(ids: selectedIds) }
                }
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(liveCount > 0 ? Palette.text : Palette.textFaint)
                .buttonStyle(.plain)
                .disabled(liveCount == 0)

                Button("Run task") {
                    withAnimation(.easeOut(duration: 0.14)) {
                        showBatchPrompt.toggle()
                    }
                }
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(accentInk)
                .buttonStyle(.plain)

                Button("Check health") {
                    Task { await model.auditCoherenceBatch(ids: selectedIds) }
                }
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(Palette.textDim)
                .buttonStyle(.plain)

                Menu("Folder") {
                    Button("Unfiled") { Task { await model.moveProfiles(selectedIds, toFolder: nil) } }
                    let folders = ProfileOrganisation.folders(in: model.profiles)
                    if !folders.isEmpty { Divider() }
                    ForEach(folders, id: \.self) { f in
                        Button(f) { Task { await model.moveProfiles(selectedIds, toFolder: f) } }
                    }
                    Divider()
                    Button("New Folder…") { newFolderName = ""; newFolderFor = selectedIds }
                }
                .menuStyle(.borderlessButton)
                .fixedSize()

                Menu("Tags") {
                    ForEach(ProfileOrganisation.tags(in: model.profiles), id: \.tag) { t in
                        let allHave = selectedIds.allSatisfy { id in
                            model.profiles.first { $0.id == id }?.tags.contains { $0.lowercased() == t.tag.lowercased() } ?? false
                        }
                        Button(allHave ? "Remove \(t.tag)" : "Add \(t.tag)") {
                            Task { await model.setTag(t.tag, on: selectedIds, present: !allHave) }
                        }
                    }
                    Divider()
                    Button("New Tag…") { newTagName = ""; newTagFor = selectedIds }
                }
                .menuStyle(.borderlessButton)
                .fixedSize()

                Button("Delete") {
                    if let onRequestBatchDelete {
                        onRequestBatchDelete()
                    } else {
                        Task { await model.deleteProfiles(ids: selectedIds) }
                    }
                }
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(failedInk)
                .buttonStyle(.plain)

                Button {
                    showBatchPrompt = false
                    model.clearBatchSelection()
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(Palette.textFaint)
                }
                .buttonStyle(.plain)
                .help("Clear selection")
            }
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 12)
        .frame(maxWidth: 680)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Palette.raised)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Palette.strokeStrong, lineWidth: 1)
        )
        .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.36 : 0.12), radius: 18, x: 0, y: 8)
    }

    // MARK: - Calm Offline, Empty & Loading Stages

    private var offlineStage: some View {
        VStack(spacing: 16) {
            Image(systemName: model.serverState.isStarting ? "hourglass" : "circle.hexagongrid.fill")
                .font(.system(size: 24, weight: .medium))
                .foregroundStyle(Palette.accent)
                .frame(width: 54, height: 54)
                .background(Palette.accent.opacity(0.12))
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))

            VStack(spacing: 6) {
                Text(model.serverState.isStarting ? "Starting Hollow…" : "Hollow server is offline")
                    .font(.system(size: 20, weight: .semibold))
                    .foregroundStyle(Palette.text)

                Text("Start the local server to open profiles, proxies, and browser agents.")
                    .font(.system(size: 13.5))
                    .foregroundStyle(Palette.textDim)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 400)
            }

            HStack(spacing: 12) {
                if !model.serverState.isStarting {
                    Button {
                        Task { await model.startServer() }
                    } label: {
                        Text("Start Server")
                            .font(.system(size: 13.5, weight: .semibold))
                            .foregroundStyle(Palette.contrastingInk(on: Palette.live, scheme: colorScheme))
                            .padding(.horizontal, 18)
                            .frame(height: 36)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.live))
                    }
                    .buttonStyle(.plain)
                }

                Button("Server settings") {
                    onNavigate(.server)
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.textDim, compact: false))
            }
            .padding(.top, 4)

            HStack(spacing: 18) {
                Button("Proxies") { onNavigate(.proxies) }
                    .buttonStyle(.plain)
                Text("·").foregroundStyle(Palette.textFaint)
                Button("Agents") { onNavigate(.agents) }
                    .buttonStyle(.plain)
                Text("·").foregroundStyle(Palette.textFaint)
                Button("Preferences") { onNavigate(.preferences) }
                    .buttonStyle(.plain)
            }
            .font(.system(size: 12.5))
            .foregroundStyle(Palette.textFaint)
            .padding(.top, 12)
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var emptyStage: some View {
        VStack(spacing: 16) {
            Image(systemName: "macwindow.badge.plus")
                .font(.system(size: 24, weight: .medium))
                .foregroundStyle(Palette.accent)
                .frame(width: 54, height: 54)
                .background(Palette.accent.opacity(0.12))
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))

            VStack(spacing: 6) {
                Text("Create your first profile")
                    .font(.system(size: 20, weight: .semibold))
                    .foregroundStyle(Palette.text)

                Text("Each profile keeps its own cookies, proxy route, device fingerprint, and agent.")
                    .font(.system(size: 13.5))
                    .foregroundStyle(Palette.textDim)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 420)
            }

            Button {
                model.requestCreateProfile()
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: "plus")
                        .font(.system(size: 12, weight: .semibold))
                    Text("New Profile")
                        .font(.system(size: 13.5, weight: .semibold))
                }
                .foregroundStyle(Palette.contrastingInk(on: Palette.accent, scheme: colorScheme))
                .padding(.horizontal, 18)
                .frame(height: 36)
                .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.accent))
            }
            .buttonStyle(.plain)
            .padding(.top, 4)
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var syncFailedStage: some View {
        EmptyState(
            icon: "exclamationmark.triangle",
            title: "Couldn't load profiles",
            message: "Retry syncing with the local server.",
            primaryTitle: "Retry",
            primaryAction: { Task { await model.refresh() } }
        )
    }

    private var loadingStage: some View {
        VStack(spacing: 10) {
            ProgressView().controlSize(.small)
            Text("Loading profiles…")
                .font(.system(size: 13))
                .foregroundStyle(Palette.textDim)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: - Helpers

    private var subtitleCountLine: String {
        let total = model.profiles.count
        let live = model.running.count
        let pWord = total == 1 ? "profile" : "profiles"
        if live > 0 {
            return "\(total) \(pWord) · \(live) running"
        }
        return "\(total) \(pWord)"
    }

    private func osName(for profile: Profile) -> String {
        if let ua = profile.settings.userAgent?.lowercased(), !ua.isEmpty {
            if ua.contains("windows") { return "Windows 11" }
            if ua.contains("android") { return "Android" }
            if ua.contains("x11") || ua.contains("linux") { return "Linux" }
            if ua.contains("macintosh") || ua.contains("mac os x") { return "macOS" }
        }
        if let identityId = profile.identityId,
           let identity = model.identities.first(where: { $0.id == identityId }) {
            switch identity.claimedOs {
            case .macos: return "macOS"
            case .windows: return "Windows 11"
            case .linux: return "Linux"
            }
        }
        return "This Mac"
    }
}
