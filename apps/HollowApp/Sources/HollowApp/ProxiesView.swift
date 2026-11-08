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
            isPresented: .constant(confirmingDelete != nil),
            titleVisibility: .visible,
            presenting: confirmingDelete
        ) { proxy in
            Button("Delete \(proxy.name)", role: .destructive) {
                Task {
                    await model.deleteProxy(id: proxy.id)
                    if draft?.id == proxy.id { draft = nil; isNew = false }
                    confirmingDelete = nil
                }
            }
            Button("Cancel", role: .cancel) { confirmingDelete = nil }
        } message: { proxy in
            let users = model.proxyInUse(proxy.id)
            if users.isEmpty {
                Text("This cannot be undone.")
            } else {
                Text("Used by \(users.map(\.name).joined(separator: ", ")). Those profiles will lose their proxy.")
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
        confirmingDelete?.hasCredentials == true
            ? "This proxy has stored credentials that cannot be recovered"
            : "Delete this proxy?"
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
                    trailing: query.isEmpty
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
                .disabled(!model.serverState.isRunning)
            }

            SearchField(placeholder: "Filter proxies", text: $query)
                .accessibilityLabel("Filter proxies")

            if model.proxies.isEmpty {
                Text("No proxies configured. A profile with no proxy connects directly.")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.top, 4)
            } else if filteredProxies.isEmpty {
                Text("No matches")
                    .font(Typo.small)
                    .foregroundStyle(Palette.textFaint)
                    .padding(.top, 4)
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
            HStack(spacing: 8) {
                StatusDot(
                    color: proxy.kind == .wireGuard ? Palette.accent : Palette.textDim,
                    size: 7
                )
                VStack(alignment: .leading, spacing: 2) {
                    Text(proxy.name)
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                    HStack(spacing: 6) {
                        Text("\(proxy.host):\(proxy.port)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textFaint)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        if proxy.hasCredentials {
                            Image(systemName: "key.fill")
                                .font(.system(size: 8))
                                .foregroundStyle(Palette.textFaint)
                        }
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
                draft = ProxyDraft(proxy: proxy)
                isNew = false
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
            form(Binding(get: { draft }, set: { self.draft = $0 }))
        } else {
            placeholder
        }
    }

    private var placeholder: some View {
        VStack(spacing: 9) {
            Image(systemName: "network")
                .font(.system(size: 24))
                .foregroundStyle(Palette.textFaint)
            Text("Select a proxy")
                .font(Typo.title)
                .foregroundStyle(Palette.textDim)
            Text("Pick one from the list to edit it, or add a new one.")
                .font(Typo.small)
                .foregroundStyle(Palette.textFaint)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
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
                        .font(.system(size: 11))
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
                .padding(18)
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
                        Text("Paste a full proxy line to populate Kind, Host, Port, Username, and Password in one step.")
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
                            .frame(maxWidth: 320)
                    }

                    FieldRow(label: "Kind") {
                        Picker("Kind", selection: draft.kind) {
                            ForEach([ProxyKind.http, .socks5, .wireGuard], id: \.self) { kind in
                                Text(kind.label).tag(kind)
                            }
                        }
                        .labelsHidden()
                        .tint(Palette.accent)
                        .frame(maxWidth: 220)
                    }

                    HStack(spacing: 9) {
                        FieldRow(label: "Host") {
                            MonoField(placeholder: "proxy.example.com", text: draft.host)
                        }
                        FieldRow(label: "Port") {
                            MonoField(placeholder: "8080", text: draft.port)
                                .frame(width: 92)
                        }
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
                            .frame(maxWidth: 320)
                            .focused($focusedField, equals: .username)
                    }

                    FieldRow(label: "Password") {
                        SecureMonoField(
                            placeholder: hadStored ? "blank removes it" : "none",
                            text: draft.password
                        )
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
                                .font(.system(size: 9))
                            Text("A password is stored but sealed and cannot be shown. Leave this blank only if you mean to remove it.")
                                .font(Typo.small)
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
                    HStack(spacing: 9) {
                        FieldRow(label: "Country") {
                            MonoField(placeholder: "NL", text: draft.expectedCountry)
                                .frame(width: 110)
                        }
                        FieldRow(label: "Egress IP") {
                            MonoField(placeholder: "203.0.113.7", text: draft.expectedIp)
                        }
                    }
                    Text("Verified against the proxy’s live egress when a profile launches. Expected country also powers ‘Match language & timezone to proxy country’.")
                        .font(Typo.small)
                        .foregroundStyle(Palette.textFaint)
                }
            }
        }
    }

    private var footer: some View {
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
                        Label("Test", systemImage: "network.badge.shield.half.filled")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                    .disabled(model.busy.contains(id) || model.busy.contains("proxy-test"))
                    .help("TCP connect to host:port (does not verify credentials)")
                    .accessibilityLabel("Test proxy connectivity")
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
                        Label("Test", systemImage: "network.badge.shield.half.filled")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                    .disabled(model.busy.contains("proxy-test") || draft.host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .help("TCP connect to host:port (does not verify credentials)")
                    .accessibilityLabel("Test proxy connectivity")
                }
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
            Text("The server replaces credentials wholesale. Saving with an empty password deletes the stored one, and it cannot be recovered afterwards. Retype the password to keep it.")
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
