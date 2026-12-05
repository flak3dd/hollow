//
//  IdentitiesView.swift
//  Hollow
//
//  Master–detail editor for the geo-identity library.
//
//  Identities are attached to profiles and applied at launch (timezone, locale,
//  geo). Deleting one that is still referenced is refused by the server; this
//  view surfaces which profiles are using it before the confirm.
//

import SwiftUI

struct IdentitiesView: View {
    @Bindable var model: AppModel
    @Environment(\.colorScheme) private var colorScheme

    private enum PendingDraftSwitch { case newDraft, select(GeoIdentity) }
    @State private var draft: IdentityDraft?
    @State private var isNew = false
    @State private var pendingDraftSwitch: PendingDraftSwitch?
    @State private var confirmingDelete: GeoIdentity?
    @State private var query = ""

    private var isDirty: Bool {
        guard let draft else { return false }
        if isNew { return draft != IdentityDraft() }
        guard let saved = model.identities.first(where: { $0.id == draft.id }) else { return false }
        return draft != IdentityDraft(identity: saved)
    }

    private func requestDraftSwitch(_ target: PendingDraftSwitch) {
        if case let .select(identity) = target, !isNew, draft?.id == identity.id { return }
        if isDirty {
            pendingDraftSwitch = target
        } else {
            applyDraftSwitch(target)
        }
    }

    private func applyDraftSwitch(_ target: PendingDraftSwitch) {
        switch target {
        case .newDraft:
            draft = IdentityDraft()
            isNew = true
        case let .select(identity):
            draft = IdentityDraft(identity: identity)
            isNew = false
        }
        confirmingDelete = nil
    }

    init(model: AppModel, initialIdentity: GeoIdentity? = nil) {
        self.model = model
        if let initialIdentity {
            self._draft = State(initialValue: IdentityDraft(identity: initialIdentity))
        }
    }

    var body: some View {
        HStack(spacing: 0) {
            list
                .frame(width: 268)
            Rectangle()
                .fill(Palette.stroke)
                .frame(width: 1)
            editor
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .task { if model.serverState.isRunning { await model.refresh() } }
        .onAppear { model.noteIdentityDraftDirty(isDirty) }
        .onDisappear { model.noteIdentityDraftDirty(false) }
        .onChange(of: isDirty) { _, dirty in model.noteIdentityDraftDirty(dirty) }
        .confirmationDialog(
            "Discard unsaved identity edits?",
            isPresented: Binding(
                get: { pendingDraftSwitch != nil },
                set: { if !$0 { pendingDraftSwitch = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button("Discard edits", role: .destructive) {
                if let pending = pendingDraftSwitch {
                    applyDraftSwitch(pending)
                }
                pendingDraftSwitch = nil
            }
            Button("Cancel", role: .cancel) { pendingDraftSwitch = nil }
        } message: {
            Text("You have unsaved changes in the identity editor. Switching now drops them.")
        }
        .confirmationDialog(
            "Delete this identity?",
            isPresented: Binding(
                get: { confirmingDelete != nil },
                set: { if !$0 { confirmingDelete = nil } }
            ),
            titleVisibility: .visible,
            presenting: confirmingDelete
        ) { identity in
            Button("Delete", role: .destructive) {
                Task {
                    await model.deleteIdentity(id: identity.id)
                    if !model.identities.contains(where: { $0.id == identity.id }), draft?.id == identity.id {
                        draft = nil; isNew = false
                    }
                    confirmingDelete = nil
                }
            }
            Button("Cancel", role: .cancel) { confirmingDelete = nil }
        } message: { identity in
            let users = model.identityInUse(identity.id)
            if users.isEmpty {
                Text("This identity will be deleted. This cannot be undone.")
            } else {
                Text("Attached to \(users.map(\.name).joined(separator: ", ")). The server refuses deletion while profiles are attached. Detach it from those profiles first.")
            }
        }
        .onChange(of: model.saveDraftSequence) { _, _ in
            guard model.hasDirtyIdentityDraft, draft?.input != nil, model.serverState.isRunning else { return }
            Task { await commit() }
        }
    }

    // MARK: - List

    private var filteredIdentities: [GeoIdentity] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return model.identities }
        return model.identities.filter {
            $0.timezone.localizedCaseInsensitiveContains(q)
                || $0.language.localizedCaseInsensitiveContains(q)
                || $0.languages.contains { $0.localizedCaseInsensitiveContains(q) }
                || $0.claimedOs.label.localizedCaseInsensitiveContains(q)
        }
    }

    private var list: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                SectionLabel(text: "Identities", trailing: !model.hasCurrentWorkspaceData ? "—" : query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                             ? "\(model.identities.count)" : "\(filteredIdentities.count)/\(model.identities.count)")
                Spacer(minLength: 4)
                Button {
                    requestDraftSwitch(.newDraft)
                } label: {
                    Image(systemName: "plus")
                }
                .buttonStyle(SlabButtonStyle())
                .help("New identity")
                .accessibilityLabel("Add identity")
                .accessibilityHint("Opens a new identity draft")
                .disabled(!model.serverState.isRunning)
            }

            SearchField(placeholder: "Filter identities", text: $query)
                .accessibilityLabel("Filter identities")

            if !model.serverState.isRunning {
                Text(model.serverState.isStarting
                     ? "Server starting. Identities will be available when it is ready."
                     : "Server unavailable. Start it to add or save identities.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }

            if isNew {
                HStack(spacing: 8) {
                    Image(systemName: "pencil")
                        .foregroundStyle(Palette.accentInk)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("New identity").font(Typo.value).foregroundStyle(Palette.text)
                        Text("Unsaved draft").font(Typo.small).foregroundStyle(Palette.textDim)
                    }
                    Spacer(minLength: 0)
                }
                .padding(10)
                .background(RoundedRectangle(cornerRadius: 7).fill(Palette.accent.opacity(0.12)))
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isSelected)
            }

            if model.identities.isEmpty && model.serverState.isRunning {
                Text(model.hasCurrentWorkspaceData
                     ? "No identities loaded. Create one, then attach it on a profile’s Overview."
                     : model.workspaceDataState == .failed ? "Could not load workspace data. Try Refresh." : "Loading identities…")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .fixedSize(horizontal: false, vertical: true)
            } else if !model.identities.isEmpty && filteredIdentities.isEmpty {
                Text("No identities match this search. Try a timezone, language, or OS.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            }

            ScrollView {
                VStack(spacing: 4) {
                    ForEach(filteredIdentities) { identity in
                        row(identity)
                    }
                }
            }
        }
        .padding(16)
        .frame(maxHeight: .infinity, alignment: .topLeading)
        .background(Palette.panel)
    }

    private func row(_ identity: GeoIdentity) -> some View {
        let isSelected = draft?.id == identity.id
        let users = model.identityInUse(identity.id)
        return Button {
            requestDraftSwitch(.select(identity))
        } label: {
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: "globe")
                    .foregroundStyle(isSelected ? Palette.accentInk : Palette.textDim)
                    .padding(.top, 2)
                VStack(alignment: .leading, spacing: 4) {
                    Text(identity.timezone)
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    Text("\(identity.language) · \(identity.claimedOs.label)")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                    Text("\(users.count) attached \(users.count == 1 ? "profile" : "profiles")")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .help(users.isEmpty ? "Not attached to a profile" : users.map(\.name).joined(separator: ", "))
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 9)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(isSelected ? Palette.accent.opacity(0.12) : Color.clear)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(identity.timezone), \(identity.language), \(identity.claimedOs.label), \(users.count) attached profiles")
        .accessibilityAddTraits(isSelected ? [.isSelected] : [])
        .contextMenu {
            Button("Edit", systemImage: "pencil") {
                requestDraftSwitch(.select(identity))
            }
            Button("New Profile from Identity", systemImage: "person.crop.circle.badge.plus") {
                Task {
                    let preset = HardwareFootprintPreset.defaultFor(claimedOs: identity.claimedOs)
                    let cityName = identity.timezone.split(separator: "/").last.map(String.init) ?? identity.timezone
                    await model.createProfile(
                        name: "\(cityName) (\(identity.claimedOs.label))",
                        color: nil,
                        proxyId: nil,
                        identityId: identity.id,
                        hardwarePreset: preset
                    )
                }
            }
            Divider()
            Button("Delete", systemImage: "trash", role: .destructive) {
                confirmingDelete = identity
            }
        }
    }

    // MARK: - Editor

    @ViewBuilder
    private var editor: some View {
        if let draft {
            form(Binding(get: { self.draft ?? draft }, set: { self.draft = $0 }))
        } else {
            placeholder
        }
    }

    private var placeholder: some View {
        EmptyState(icon: "globe", title: model.serverState.isRunning ? "Select an identity" : "Identity library unavailable", message: model.serverState.isRunning ? "Choose an identity to view its settings and profile attachments, or add a new one." : "Start the server to load and manage identities.")
    }

    private func form(_ draft: Binding<IdentityDraft>) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    VStack(alignment: .leading, spacing: 6) {
                        SectionLabel(text: isNew ? "New identity" : "Identity")
                        Text(isNew ? "Add a reusable geo identity" : draft.wrappedValue.title)
                            .font(Typo.title)
                            .foregroundStyle(Palette.text)
                        if let id = draft.wrappedValue.id {
                            let users = model.identityInUse(id)
                            Text(users.isEmpty ? "Not attached to any profiles" : "Attached to \(users.count) \(users.count == 1 ? "profile" : "profiles"): \(users.map(\.name).joined(separator: ", "))")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }

                    VStack(alignment: .leading, spacing: 10) {
                        SectionLabel(text: "Quick presets")
                        Text("Presets fill timezone, language, and location. Highlighting indicates a matching timezone only.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)
                        LazyVGrid(
                            columns: Array(repeating: GridItem(.flexible(minimum: 112), spacing: 6), count: 5),
                            alignment: .leading,
                            spacing: 6
                        ) {
                            ForEach(GeoIdentityPreset.all) { preset in
                                let isMatch = draft.wrappedValue.timezone == preset.timezone
                                let activeInk = Palette.contrastingInk(on: Palette.accent, scheme: colorScheme)
                                Button {
                                    draft.wrappedValue.applyPreset(preset)
                                } label: {
                                    HStack(spacing: 5) {
                                        Text(preset.countryCode)
                                            .font(Typo.monoMicro.weight(.bold))
                                            .foregroundStyle(isMatch ? activeInk.opacity(0.84) : Palette.textFaint)
                                        Text(preset.city)
                                            .font(Typo.small.weight(isMatch ? .semibold : .medium))
                                            .foregroundStyle(isMatch ? activeInk : Palette.textDim)
                                            .lineLimit(1)
                                        Spacer(minLength: 0)
                                    }
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                }
                                .buttonStyle(SlabButtonStyle(tint: isMatch ? Palette.accent : Palette.textDim, filled: isMatch, compact: true))
                                .help("\(preset.timezone) · \(preset.language) · (\(preset.latitude), \(preset.longitude))")
                                .accessibilityHint("Fills timezone, language, and location fields")
                            }
                        }
                    }

                    SectionLabel(text: "Identity settings")
                    Card {
                        VStack(alignment: .leading, spacing: 9) {
                            FieldRow(label: "Timezone") {
                                MonoField(placeholder: "Australia/Melbourne", text: draft.timezone)
                                    .accessibilityLabel("Timezone")
                                    .frame(maxWidth: 320)
                            }
                            FieldRow(label: "Offset (min)") {
                                MonoField(placeholder: "600", text: draft.timezoneOffsetMinutes)
                                    .accessibilityLabel("Timezone offset in minutes")
                                    .frame(maxWidth: 110)
                            }
                            FieldRow(label: "Language") {
                                MonoField(placeholder: "en-AU", text: draft.language)
                                    .accessibilityLabel("Language")
                                    .frame(maxWidth: 160)
                            }
                            FieldRow(label: "Languages") {
                                MonoField(placeholder: "en-AU, en", text: draft.languagesCSV)
                                    .accessibilityLabel("Languages, comma separated")
                                    .frame(maxWidth: 320)
                            }
                            FieldRow(label: "Latitude") {
                                MonoField(placeholder: "-37.8136", text: draft.latitude)
                                    .accessibilityLabel("Latitude")
                                    .frame(maxWidth: 180)
                            }
                            FieldRow(label: "Longitude") {
                                MonoField(placeholder: "144.9631", text: draft.longitude)
                                    .accessibilityLabel("Longitude")
                                    .frame(maxWidth: 180)
                            }
                            FieldRow(label: "Accuracy (m)") {
                                MonoField(placeholder: "100", text: draft.accuracyMetres)
                                    .accessibilityLabel("Accuracy in metres")
                                    .frame(maxWidth: 110)
                            }
                            FieldRow(label: "Claimed OS") {
                                Picker("OS", selection: draft.claimedOs) {
                                    ForEach(ClaimedOs.allCases, id: \.self) { os in
                                        Text(os.label).tag(os)
                                    }
                                }
                                .labelsHidden()
                                .accessibilityLabel("Claimed operating system")
                                .tint(Palette.accent)
                                .frame(maxWidth: 180)
                            }
                        }
                    }

                    Text("At launch, an attached identity overrides the profile’s free-form timezone, accept-languages, and geolocation. It also supplies a matching \(draft.wrappedValue.claimedOs.label) hardware and WebGL blueprint when the profile has not set its own.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: 760, alignment: .leading)
                .padding(18)
                .frame(maxWidth: .infinity, alignment: .leading)
            }

            Rectangle().fill(Palette.stroke).frame(height: 1)
            footer
        }
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let draft, let message = draft.validationMessage {
                Text("To save: \(message)")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            } else if !model.serverState.isRunning {
                Text("Start the server to save changes.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
            }
            HStack(spacing: 9) {
                if let draft, let id = draft.id {
                    Button {
                        if let identity = model.identities.first(where: { $0.id == id }) {
                            confirmingDelete = identity
                        }
                    } label: {
                        Label("Delete", systemImage: "trash")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                    .disabled(model.busy.contains(id))

                    Button {
                        if let identity = model.identities.first(where: { $0.id == id }) {
                            Task {
                                let preset = HardwareFootprintPreset.defaultFor(claimedOs: identity.claimedOs)
                                let cityName = identity.timezone.split(separator: "/").last.map(String.init) ?? identity.timezone
                                await model.createProfile(
                                    name: "\(cityName) (\(identity.claimedOs.label))",
                                    color: nil,
                                    proxyId: nil,
                                    identityId: identity.id,
                                    hardwarePreset: preset
                                )
                            }
                        }
                    } label: {
                        Label("Create profile", systemImage: "person.crop.circle.badge.plus")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                    .help("Create a profile attached to this saved identity")
                    .disabled(!model.serverState.isRunning)
                }
            }

            HStack(spacing: 9) {
                Spacer(minLength: 8)
                Button("Cancel") {
                    self.draft = nil
                    isNew = false
                }
                .buttonStyle(SlabButtonStyle())

                Button {
                    Task { await commit() }
                } label: {
                    Text(isNew ? "Add identity" : "Save")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(draft?.input == nil || !model.serverState.isRunning)
            }
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 12)
    }

    private func commit() async {
        guard let draft else { return }
        if let saved = await model.saveIdentity(draft) {
            self.draft = IdentityDraft(identity: saved)
            isNew = false
        }
    }
}
