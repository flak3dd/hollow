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

    @State private var draft: IdentityDraft?
    @State private var isNew = false
    @State private var confirmingDelete: GeoIdentity?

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
        .confirmationDialog(
            "Delete this identity?",
            isPresented: .constant(confirmingDelete != nil),
            titleVisibility: .visible,
            presenting: confirmingDelete
        ) { identity in
            Button("Delete", role: .destructive) {
                Task {
                    await model.deleteIdentity(id: identity.id)
                    if draft?.id == identity.id { draft = nil; isNew = false }
                    confirmingDelete = nil
                }
            }
            Button("Cancel", role: .cancel) { confirmingDelete = nil }
        } message: { identity in
            let users = model.identityInUse(identity.id)
            if users.isEmpty {
                Text("This cannot be undone.")
            } else {
                Text("Used by \(users.map(\.name).joined(separator: ", ")). Delete is refused while attached.")
            }
        }
    }

    // MARK: - List

    private var list: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                SectionLabel(text: "Identities", trailing: "\(model.identities.count)")
                Spacer(minLength: 4)
                Button {
                    draft = IdentityDraft()
                    isNew = true
                    confirmingDelete = nil
                } label: {
                    Image(systemName: "plus")
                }
                .buttonStyle(SlabButtonStyle())
                .help("New identity")
                .disabled(!model.serverState.isRunning)
            }

            if model.identities.isEmpty {
                Text("No identities yet. Create one, then attach it on a profile’s Overview.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.top, 4)
            }

            ScrollView {
                VStack(spacing: 4) {
                    ForEach(model.identities) { identity in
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
            draft = IdentityDraft(identity: identity)
            isNew = false
            confirmingDelete = nil
        } label: {
            HStack(spacing: 8) {
                StatusDot(color: Palette.accent, size: 7)
                VStack(alignment: .leading, spacing: 2) {
                    Text(identity.timezone)
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    HStack(spacing: 6) {
                        Text(identity.language)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                        Text(identity.claimedOs.label)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                        if !users.isEmpty {
                            Text("\(users.count)")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textFaint)
                                .help(users.map(\.name).joined(separator: ", "))
                        }
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(isSelected ? Color.white.opacity(0.07) : Color.clear)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button("Edit", systemImage: "pencil") {
                draft = IdentityDraft(identity: identity)
                isNew = false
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
            form(Binding(get: { draft }, set: { self.draft = $0 }))
        } else {
            placeholder
        }
    }

    private var placeholder: some View {
        VStack(spacing: 9) {
            Image(systemName: "globe")
                .font(.system(size: 24))
                .foregroundStyle(Palette.textFaint)
            Text("Select an identity")
                .font(Typo.title)
                .foregroundStyle(Palette.textDim)
            Text("Pick one from the list to edit it, or add a new one.")
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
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
                    }

                    VStack(alignment: .leading, spacing: 10) {
                        SectionLabel(text: "Quick presets")
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 6) {
                                ForEach(GeoIdentityPreset.all) { preset in
                                    let isMatch = draft.wrappedValue.timezone == preset.timezone
                                    Button {
                                        draft.wrappedValue.applyPreset(preset)
                                    } label: {
                                        HStack(spacing: 5) {
                                            Text(preset.countryCode)
                                                .font(Typo.monoSmall)
                                                .foregroundStyle(isMatch ? Palette.accent : Palette.textFaint)
                                            Text(preset.city)
                                                .font(Typo.small)
                                                .foregroundStyle(isMatch ? Palette.text : Palette.textDim)
                                        }
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: isMatch ? Palette.accent : Palette.textDim, filled: isMatch))
                                    .help("\(preset.timezone) · \(preset.language) · (\(preset.latitude), \(preset.longitude))")
                                }
                            }
                        }
                    }

                    Card {
                        VStack(alignment: .leading, spacing: 9) {
                            FieldRow(label: "Timezone") {
                                MonoField(placeholder: "Australia/Melbourne", text: draft.timezone)
                                    .frame(maxWidth: 320)
                            }
                            FieldRow(label: "Offset (min)") {
                                MonoField(placeholder: "600", text: draft.timezoneOffsetMinutes)
                                    .frame(width: 110)
                            }
                            FieldRow(label: "Language") {
                                MonoField(placeholder: "en-AU", text: draft.language)
                                    .frame(maxWidth: 160)
                            }
                            FieldRow(label: "Languages") {
                                MonoField(placeholder: "en-AU, en", text: draft.languagesCSV)
                                    .frame(maxWidth: 320)
                            }
                            HStack(spacing: 9) {
                                FieldRow(label: "Latitude") {
                                    MonoField(placeholder: "-37.8136", text: draft.latitude)
                                }
                                FieldRow(label: "Longitude") {
                                    MonoField(placeholder: "144.9631", text: draft.longitude)
                                }
                            }
                            FieldRow(label: "Accuracy (m)") {
                                MonoField(placeholder: "100", text: draft.accuracyMetres)
                                    .frame(width: 110)
                            }
                            FieldRow(label: "Claimed OS") {
                                Picker("OS", selection: draft.claimedOs) {
                                    ForEach(ClaimedOs.allCases, id: \.self) { os in
                                        Text(os.label).tag(os)
                                    }
                                }
                                .labelsHidden()
                                .tint(Palette.accent)
                                .frame(maxWidth: 180)
                            }
                        }
                    }

                    Text("At launch, an attached identity overrides free-form timezone, accept-languages, andgeolocation, and automatically supplies a matching \(draft.wrappedValue.claimedOs.label) hardware & WebGL blueprint when the profile has not set its own.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
                .padding(18)
            }

            Rectangle().fill(Palette.stroke).frame(height: 1)
            footer
        }
    }

    private var footer: some View {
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
                    Label("Create Profile from Identity", systemImage: "person.crop.circle.badge.plus")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                .disabled(!model.serverState.isRunning)
            }

            Spacer(minLength: 8)

            if let draft, let message = draft.validationMessage {
                Text(message)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
            }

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
