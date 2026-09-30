//
//  PersonasView.swift
//  Hollow
//
//  Master–detail editor for the persona library (synthetic PII fields).
//

import SwiftUI

struct PersonasView: View {
    @Bindable var model: AppModel

    @State private var draft: PersonaDraft?
    @State private var isNew = false
    @State private var confirmingDelete: Persona?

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
            "Delete this persona?",
            isPresented: .constant(confirmingDelete != nil),
            titleVisibility: .visible,
            presenting: confirmingDelete
        ) { persona in
            Button("Delete", role: .destructive) {
                Task {
                    await model.deletePersona(id: persona.id)
                    if draft?.id == persona.id { draft = nil; isNew = false }
                    confirmingDelete = nil
                }
            }
            Button("Cancel", role: .cancel) { confirmingDelete = nil }
        } message: { persona in
            let users = model.personaInUse(persona.id)
            if users.isEmpty {
                Text("This cannot be undone.")
            } else {
                Text("Used by \(users.map(\.name).joined(separator: ", ")). Delete is refused while attached.")
            }
        }
    }

    private var list: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                SectionLabel(text: "Personas", trailing: "\(model.personas.count)")
                Spacer(minLength: 4)
                Button {
                    draft = PersonaDraft()
                    isNew = true
                    confirmingDelete = nil
                } label: {
                    Image(systemName: "plus")
                }
                .buttonStyle(SlabButtonStyle())
                .help("New persona")
                .disabled(!model.serverState.isRunning)
            }

            if model.personas.isEmpty {
                Text("No personas yet. Fields here are presented to sites as synthetic PII.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.top, 4)
            }

            ScrollView {
                VStack(spacing: 4) {
                    ForEach(model.personas) { persona in
                        row(persona)
                    }
                }
            }
        }
        .padding(16)
        .frame(maxHeight: .infinity, alignment: .topLeading)
        .background(Palette.panel)
    }

    private func row(_ persona: Persona) -> some View {
        let isSelected = draft?.id == persona.id
        let users = model.personaInUse(persona.id)
        let label = PersonaDraft(persona: persona).summary
        return Button {
            draft = PersonaDraft(persona: persona)
            isNew = false
            confirmingDelete = nil
        } label: {
            HStack(spacing: 8) {
                StatusDot(color: Palette.starting, size: 7)
                VStack(alignment: .leading, spacing: 2) {
                    Text(shortId(persona.id))
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    HStack(spacing: 6) {
                        Text(label)
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                            .lineLimit(1)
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
                draft = PersonaDraft(persona: persona)
                isNew = false
            }
            Button("Delete", systemImage: "trash", role: .destructive) {
                confirmingDelete = persona
            }
        }
    }

    @ViewBuilder
    private var editor: some View {
        if let draft {
            form(Binding(get: { draft }, set: { self.draft = $0 }))
        } else {
            VStack(spacing: 9) {
                Image(systemName: "person.text.rectangle")
                    .font(.system(size: 24))
                    .foregroundStyle(Palette.textFaint)
                Text("Select a persona")
                    .font(Typo.title)
                    .foregroundStyle(Palette.textDim)
                Text("Pick one from the list to edit it, or add a new one.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func form(_ draft: Binding<PersonaDraft>) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    VStack(alignment: .leading, spacing: 6) {
                        SectionLabel(text: isNew ? "New persona" : "Persona")
                        Text(isNew ? "Add synthetic PII fields" : draft.wrappedValue.summary)
                            .font(Typo.title)
                            .foregroundStyle(Palette.text)
                            .lineLimit(2)
                    }

                    Card {
                        VStack(alignment: .leading, spacing: 9) {
                            ForEach(draft.wrappedValue.keys.indices, id: \.self) { index in
                                HStack(spacing: 8) {
                                    MonoField(
                                        placeholder: "key",
                                        text: Binding(
                                            get: { draft.wrappedValue.keys[index] },
                                            set: { draft.wrappedValue.keys[index] = $0 }
                                        )
                                    )
                                    .frame(maxWidth: 160)
                                    MonoField(
                                        placeholder: "value",
                                        text: Binding(
                                            get: { draft.wrappedValue.values[index] },
                                            set: { draft.wrappedValue.values[index] = $0 }
                                        )
                                    )
                                    Button {
                                        draft.wrappedValue.keys.remove(at: index)
                                        draft.wrappedValue.values.remove(at: index)
                                        if draft.wrappedValue.keys.isEmpty {
                                            draft.wrappedValue.keys = [""]
                                            draft.wrappedValue.values = [""]
                                        }
                                    } label: {
                                        Image(systemName: "minus.circle")
                                    }
                                    .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                                    .disabled(draft.wrappedValue.keys.count == 1
                                        && draft.wrappedValue.keys[0].isEmpty)
                                }
                            }

                            Button {
                                draft.wrappedValue.keys.append("")
                                draft.wrappedValue.values.append("")
                            } label: {
                                Label("Add field", systemImage: "plus")
                            }
                            .buttonStyle(SlabButtonStyle())
                        }
                    }

                    Text("Empty keys are dropped on save. Personas do not change browser geo — attach an identity for that.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
                .padding(18)
            }

            Rectangle().fill(Palette.stroke).frame(height: 1)
            HStack(spacing: 9) {
                if let current = self.draft, let id = current.id {
                    Button {
                        if let persona = model.personas.first(where: { $0.id == id }) {
                            confirmingDelete = persona
                        }
                    } label: {
                        Label("Delete", systemImage: "trash")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                    .disabled(model.busy.contains(id))
                }

                Spacer(minLength: 8)

                Button("Cancel") {
                    self.draft = nil
                    isNew = false
                }
                .buttonStyle(SlabButtonStyle())

                Button {
                    Task { await commit() }
                } label: {
                    Text(isNew ? "Add persona" : "Save")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(!model.serverState.isRunning)
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 12)
        }
    }

    private func commit() async {
        guard let draft else { return }
        if let saved = await model.savePersona(draft) {
            self.draft = PersonaDraft(persona: saved)
            isNew = false
        }
    }

    private func shortId(_ id: String) -> String {
        let prefix = id.prefix(8)
        return String(prefix)
    }
}
