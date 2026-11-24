//
//  ProxiesView.swift
//  Hollow
//
//  Master–detail editor for the proxy library.
//
//  Proxies are referenced by profiles, so this pane has to do more than list
//  them: it creates them, edits them, and refuses to delete one that profiles
//  are still pointing at without saying who.
//
//  The password is the awkward field. The server seals it on the way in and has
//  no read endpoint, so this view can show that credentials exist but never
//  what they are. Every edit therefore has three states, not two — see
//  `ProxyDraft`.
//

import SwiftUI

struct ProxiesView: View {
    @Bindable var model: AppModel

    /// The proxy being edited, or a blank draft for a new one. `nil` means the
    /// editor is closed.
    @State private var draft: ProxyDraft?
    /// Set when the editor holds a blank draft, so the list can show a
    /// placeholder row and know the new entry has not been saved yet.
    @State private var isNew = false
    @State private var confirmingDelete: ProxyView?
    @State private var confirmingCredentialLoss = false
    @State private var query = ""
    @State private var quickPasteText = ""
    @State private var quickPasteError = false
    /// Drives initial keyboard focus when a launch failure sent the user here
    /// to re-enter one specific proxy's credentials.
    private enum Field { case username, password }
    @FocusState private var focusedField: Field?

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
        .onAppear { consumePendingFix() }
        .onChange(of: model.pendingFixProxyId) { _, _ in consumePendingFix() }
        .confirmationDialog(
            confirmTitle,
            isPresented: Binding(
                get: { confirmingDelete != nil },
                set: { if !$0 { confirmingDelete = nil } }
            ),
            titleVisibility: .visible,
            presenting: confirmingDelete
        ) { proxy in
            Button("Delete \(proxy.name)", role: .destructive) {
                Task {
                    await model.deleteProxy(id: proxy.id)
                    if !model.proxies.contains(where: { $0.id == proxy.id }), draft?.id == proxy.id {
                        draft = nil; isNew = false
                    }
                    confirmingDelete = nil
                }
            }
            Button("Cancel", role: .cancel) { confirmingDelete = nil }
        } message: { proxy in
            let users = model.proxyInUse(proxy.id)
            if users.isEmpty {
                Text(proxy.hasCredentials
                     ? "The proxy and its stored credentials will be deleted. The credentials cannot be recovered."
                     : "The proxy will be deleted. This cannot be undone.")
            } else {
                Text("Attached to \(users.map(\.name).joined(separator: ", ")). The server refuses deletion while profiles are attached. Detach it from those profiles first.")
            }
        }
    }

    /// Deep-link consumption: a launch 409 pointed here at one specific proxy
    /// whose stored password no longer opens. Open it in the editor with the
    /// password field focused, and say why the user landed mid-editor.
    ///
    /// `pendingFixProxyId` is one-shot on the model so a stale 409 never
    /// re-opens an editor uninvited later; the id lives here afterwards, and
    /// the hint it drives disappears on its own the moment a different row is
    /// selected (`fixProxyId == draft?.id` stops matching).
    private func consumePendingFix() {
        guard let id = model.pendingFixProxyId else { return }
        model.pendingFixProxyId = nil
        guard let proxy = model.proxies.first(where: { $0.id == id }) else {
            // Deleted meanwhile, or an id from an older install: nothing to
            // pre-open, so leave the plain list rather than failing loudly.
            return
        }
        fixProxyId = id
        draft = ProxyDraft(proxy: proxy)
        isNew = false
        confirmingDelete = nil
        quickPasteText = ""
        quickPasteError = false
        focusedField = .username
    }

    /// The proxy this editor was opened on by a launch 409, if any.
    @State private var fixProxyId: String?

    /// The proxy this editor was opened on by a launch 409, when that is the
    /// row still being edited. Nil the moment another row is picked or the
    /// editor closes, so the hint cannot go stale.
    private var fixTarget: ProxyView? {
        guard let fixProxyId, let id = draft?.id, fixProxyId == id else { return nil }
        return model.proxies.first { $0.id == id }
    }

    private var confirmTitle: String {
        "Delete this proxy?"
    }

    private var filteredProxies: [ProxyView] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return model.proxies }
        return model.proxies.filter {
            $0.name.localizedCaseInsensitiveContains(q)
                || $0.host.localizedCaseInsensitiveContains(q)
                || $0.kind.label.localizedCaseInsensitiveContains(q)
        }
    }

    // MARK: - List

    private var list: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                SectionLabel(
                    text: "Proxies",
                    trailing: !model.hasCurrentWorkspaceData ? "—" : query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        ? "\(model.proxies.count)"
                        : "\(filteredProxies.count)/\(model.proxies.count)"
                )
                Spacer(minLength: 4)
                Button {
                    draft = ProxyDraft()
                    isNew = true
                    confirmingDelete = nil
                    quickPasteText = ""
                    quickPasteError = false
                } label: {
                    Image(systemName: "plus")
                }
                .buttonStyle(SlabButtonStyle())
                .help("New proxy")
                .accessibilityLabel("Add proxy")
                .accessibilityHint("Opens a new proxy draft")
                .disabled(!model.serverState.isRunning)
            }

            SearchField(placeholder: "Filter proxies", text: $query)
                .accessibilityLabel("Filter proxies")

            if !model.serverState.isRunning {
                Text(model.serverState.isStarting
                     ? "Server starting. Proxies will be available when it is ready."
                     : "Server unavailable. Start it to add or save proxies.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }

            if isNew {
                HStack(spacing: 8) {
                    Image(systemName: "pencil")
                        .foregroundStyle(Palette.accent)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("New proxy").font(Typo.value).foregroundStyle(Palette.text)
                        Text("Unsaved draft").font(Typo.small).foregroundStyle(Palette.textDim)
                    }
                    Spacer(minLength: 0)
                }
                .padding(10)
                .background(RoundedRectangle(cornerRadius: 7).fill(Palette.accent.opacity(0.12)))
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isSelected)
            }

            if model.proxies.isEmpty && model.serverState.isRunning {
                Text(model.hasCurrentWorkspaceData
                     ? "No proxies yet. Add one to attach it to a profile. Profiles without a proxy connect directly."
                     : model.workspaceDataState == .failed ? "Could not load the proxy library. Try Refresh." : "Loading proxies…")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            } else if !model.proxies.isEmpty && filteredProxies.isEmpty {
                Text("No proxies match this search. Try another name, host, or kind.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            }

            ScrollView {
                VStack(spacing: 4) {
                    ForEach(filteredProxies) { proxy in
                        row(proxy)
                    }
                }
            }
        }
        .padding(16)
        .frame(maxHeight: .infinity, alignment: .topLeading)
        .background(Palette.panel)
    }

    private func row(_ proxy: ProxyView) -> some View {
        let isSelected = draft?.id == proxy.id
        let users = model.proxyInUse(proxy.id)
        return Button {
            draft = ProxyDraft(proxy: proxy)
            isNew = false
            confirmingDelete = nil
            quickPasteText = ""
            quickPasteError = false
        } label: {
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: "network")
                    .foregroundStyle(isSelected ? Palette.accent : Palette.textDim)
                    .padding(.top, 2)
                VStack(alignment: .leading, spacing: 4) {
                    Text(proxy.name)
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    Text("\(proxy.kind.label) · \(proxy.host):\(proxy.port)")
                        .font(Typo.monoSmall)
                        .foregroundStyle(Palette.textDim)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Text("\(proxy.hasCredentials ? "Credentials stored" : "No credentials") · \(users.count) \(users.count == 1 ? "profile" : "profiles")")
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
        .accessibilityLabel("\(proxy.name), \(proxy.kind.label), \(proxy.host), port \(proxy.port), \(proxy.hasCredentials ? "credentials stored" : "no credentials"), \(users.count) attached profiles")
        .accessibilityAddTraits(isSelected ? [.isSelected] : [])
        .contextMenu {
            Button("Edit", systemImage: "pencil") {
                draft = ProxyDraft(proxy: proxy)
                isNew = false
                confirmingDelete = nil
                quickPasteText = ""
                quickPasteError = false
            }
            Button("Delete", systemImage: "trash", role: .destructive) {
                confirmingDelete = proxy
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
        EmptyState(icon: "network", title: model.serverState.isRunning ? "Select a proxy" : "Proxy library unavailable", message: model.serverState.isRunning ? "Choose a proxy to view its settings and profile attachments, or add a new one." : "Start the server to load and manage proxies.")
    }

    private func form(_ draft: Binding<ProxyDraft>) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if let target = fixTarget {
                // The user arrived mid-editor from a launch failure: a stored
                // password that no longer opens. Without this line the editor
                // looks like it opened for no reason, and "leave blank only if
                // you mean to remove it" reads like the opposite of advice.
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(.subheadline))
                        .foregroundStyle(Palette.failed)
                    Text(
                        target.hasCredentials
                            ? "\(target.name) blocked a launch: its stored credentials could not be opened or were rejected by \(target.host):\(target.port). Re-enter the username and password below and save."
                            : "\(target.name) (\(target.host):\(target.port)) requires authentication (HTTP 407), but no username and password are saved for it. Enter the username and password below and save."
                    )
                        .font(Typo.small)
                        .foregroundStyle(Palette.text)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.horizontal, 18)
                .padding(.top, 14)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    header(draft.wrappedValue)
                    quickPasteCard(draft)
                    endpointCard(draft)
                    credentialsCard(draft)
                    expectationsCard(draft)
                }
                .frame(maxWidth: 760, alignment: .leading)
                .padding(18)
                .frame(maxWidth: .infinity, alignment: .leading)
            }

            Rectangle().fill(Palette.stroke).frame(height: 1)
            footer
        }
    }

    private func quickPasteCard(_ draft: Binding<ProxyDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Quick paste")
            Card {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        MonoField(
                            placeholder: "socks5://user:pass@host:port or host:port:user:pass",
                            text: $quickPasteText
                        )
                        .accessibilityLabel("Proxy string to parse")
                        .accessibilityHint("Text is visible while entered")
                        .onSubmit {
                            applyQuickPaste(to: draft)
                        }
                        Button("Parse") {
                            applyQuickPaste(to: draft)
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                        .disabled(quickPasteText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                    if quickPasteError {
                        Text("Could not parse proxy string. Expected scheme://user:pass@host:port, user:pass@host:port, host:port:user:pass, or host:port.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.failed)
                    } else {
                        Text("Paste a proxy line to fill the endpoint and any supplied credentials. Text entered here is visible until parsed.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
            }
        }
    }

    private func applyQuickPaste(to draft: Binding<ProxyDraft>) {
        if draft.wrappedValue.applyQuickPaste(quickPasteText) {
            quickPasteError = false
            quickPasteText = ""
        } else {
            quickPasteError = true
        }
    }

    private func header(_ draft: ProxyDraft) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            SectionLabel(text: isNew ? "New proxy" : "Proxy")
            Text(isNew ? "Add a proxy to the library" : draftTitle)
                .font(Typo.title)
                .foregroundStyle(Palette.text)
            if let id = draft.id {
                let users = model.proxyInUse(id)
                Text(users.isEmpty ? "Not attached to any profiles" : "Attached to \(users.count) \(users.count == 1 ? "profile" : "profiles"): \(users.map(\.name).joined(separator: ", "))")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                Text("Saving updates the library entry. Running sessions do not automatically adopt changes; relaunch a profile to use the saved settings.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var draftTitle: String {
        guard let id = draft?.id,
              let proxy = model.proxies.first(where: { $0.id == id }) else { return "" }
        return proxy.name
    }

    private func endpointCard(_ draft: Binding<ProxyDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Endpoint")
            Card {
                VStack(alignment: .leading, spacing: 9) {
                    FieldRow(label: "Name") {
                        MonoField(placeholder: "Office egress", text: draft.name)
                            .accessibilityLabel("Proxy name")
                            .frame(maxWidth: 320)
                    }

                    FieldRow(label: "Kind") {
                        Picker("Kind", selection: draft.kind) {
                            ForEach([ProxyKind.http, .socks5], id: \.self) { kind in
                                Text(kind.label).tag(kind)
                            }
                        }
                        .labelsHidden()
                        .accessibilityLabel("Proxy kind")
                        .tint(Palette.accent)
                        .frame(maxWidth: 220)
                        .onChange(of: draft.wrappedValue.kind) { _, newKind in
                            if newKind != .socks5 {
                                draft.wrappedValue.socksRemoteDns = false
                            } else if draft.wrappedValue.isNew {
                                draft.wrappedValue.socksRemoteDns = true
                            }
                        }
                    }

                    FieldRow(label: "Host") {
                        MonoField(placeholder: "proxy.example.com", text: draft.host)
                            .accessibilityLabel("Proxy host")
                            .frame(maxWidth: 320)
                    }
                    FieldRow(label: "Port") {
                        MonoField(placeholder: "8080", text: draft.port)
                            .accessibilityLabel("Proxy port")
                            .frame(maxWidth: 110)
                    }

                    Toggle("Resolve DNS on the proxy (SOCKS5)", isOn: draft.socksRemoteDns)
                        .toggleStyle(.switch)
                        .tint(Palette.accent)
                        .font(Typo.body)
                        .foregroundStyle(Palette.textDim)
                        .disabled(draft.wrappedValue.kind != .socks5)
                }
            }
        }
    }

    private func credentialsCard(_ draft: Binding<ProxyDraft>) -> some View {
        let hadStored = draft.wrappedValue.hadStoredCredentials
        return VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Credentials")
            Card {
                VStack(alignment: .leading, spacing: 9) {
                    FieldRow(label: "Username") {
                        MonoField(placeholder: "none", text: draft.username)
                            .accessibilityLabel("Proxy username")
                            .frame(maxWidth: 320)
                            .focused($focusedField, equals: .username)
                    }

                    FieldRow(label: "Password") {
                        SecureMonoField(
                            placeholder: hadStored ? "blank removes it" : "none",
                            text: draft.password
                        )
                        .accessibilityLabel("Proxy password")
                        .frame(maxWidth: 320)
                        .focused($focusedField, equals: .password)
                    }

                    if hadStored {
                        // The server replaces credentials wholesale, so a save
                        // with this left blank deletes the sealed password. It
                        // cannot be prefilled and it cannot be recovered, so
                        // saying so is the only honest option.
                        HStack(spacing: 6) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(.caption2))
                            Text("The stored username and password cannot be shown. To keep credentials when saving any changes, re-enter both. Leaving both blank removes them after confirmation.")
                                .font(Typo.small)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .foregroundStyle(Palette.textDim)
                    } else {
                        Text("A username and a password must be set together, or neither.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
            }
        }
    }

    private func expectationsCard(_ draft: Binding<ProxyDraft>) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Expectations")
            Card {
                VStack(alignment: .leading, spacing: 9) {
                    FieldRow(label: "Country") {
                        MonoField(placeholder: "NL", text: draft.expectedCountry)
                            .accessibilityLabel("Expected country")
                            .frame(maxWidth: 110)
                    }
                    FieldRow(label: "Egress IP") {
                        MonoField(placeholder: "203.0.113.7", text: draft.expectedIp)
                            .accessibilityLabel("Expected egress IP")
                            .frame(maxWidth: 320)
                    }
                    Text("Verified against the proxy’s live egress when a profile launches. Expected country also powers ‘Match language & timezone to proxy country’.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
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
                if let draft {
                    if let id = draft.id, let proxy = model.proxies.first(where: { $0.id == id }) {
                        Button {
                            confirmingDelete = proxy
                        } label: {
                            Label("Delete", systemImage: "trash")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                        .disabled(model.busy.contains(id))

                        Button {
                            Task { await model.testProxy(id: id) }
                        } label: {
                            Label("Test saved TCP", systemImage: "network.badge.shield.half.filled")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                        .disabled(model.busy.contains(id) || model.busy.contains("proxy-test"))
                        .help("Test the saved host and port over TCP; does not verify credentials or the proxy tunnel")
                        .accessibilityLabel("Test saved proxy TCP connectivity")
                        .accessibilityHint("Does not verify credentials or the proxy tunnel")
                    } else if draft.id == nil, let port = draft.parsedPort {
                        // Unsaved draft: probe the typed endpoint without requiring a save.
                        Button {
                            Task {
                                await model.testProxyEndpoint(
                                    name: draft.name.isEmpty ? "draft" : draft.name,
                                    host: draft.host,
                                    port: port,
                                    kind: draft.kind
                                )
                            }
                        } label: {
                            Label("Test draft TCP", systemImage: "network.badge.shield.half.filled")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                        .disabled(model.busy.contains("proxy-test") || draft.host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        .help("Test the draft host and port over TCP; does not verify credentials or the proxy tunnel")
                        .accessibilityLabel("Test draft proxy TCP connectivity")
                        .accessibilityHint("Does not verify credentials or the proxy tunnel")
                    }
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
                    guard let draft else { return }
                    if draft.clearsStoredCredentials {
                        confirmingCredentialLoss = true
                    } else {
                        Task { await commit() }
                    }
                } label: {
                    Text(isNew ? "Add proxy" : "Save")
                }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                .disabled(draft?.input == nil || !model.serverState.isRunning)
            }
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 12)
        .confirmationDialog(
            "Remove the stored password?",
            isPresented: Binding(
                get: { draft?.clearsStoredCredentials == true && confirmingCredentialLoss },
                set: { if !$0 { confirmingCredentialLoss = false } }
            ),
            titleVisibility: .visible
        ) {
            Button("Remove it and save", role: .destructive) {
                confirmingCredentialLoss = false
                Task { await commit() }
            }
            Button("Cancel", role: .cancel) { confirmingCredentialLoss = false }
        } message: {
            Text("The server replaces credentials wholesale. Saving with both fields empty deletes the stored credentials, and they cannot be recovered afterwards. Re-enter both username and password to keep credentials.")
        }
    }

    /// The save path once any destructive confirmation has been dealt with.
    private func commit() async {
        guard let draft else { return }
        let fixing = fixProxyId != nil && fixProxyId == draft.id
        if let saved = await model.save(draft, fixingCredentials: fixing) {
            self.draft = ProxyDraft(proxy: saved)
            isNew = false
            if fixing { fixProxyId = nil }
        }
    }
}
