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
    private enum PendingDraftSwitch { case newDraft, select(ProxyView), fix(ProxyView) }
    private struct ProbeInvalidationKey: Equatable {
        let id: String?
        let fingerprint: String
    }
    @State private var pendingDraftSwitch: PendingDraftSwitch?
    @State private var confirmingDelete: ProxyView?
    @State private var confirmingCredentialLoss = false
    @State private var query = ""
    @State private var quickPasteText = ""
    @State private var quickPasteError = false
    /// Drives initial keyboard focus when a launch failure sent the user here
    /// to re-enter one specific proxy's credentials.
    private enum Field { case username, password }
    @FocusState private var focusedField: Field?

    private var isDirty: Bool {
        guard let draft else { return false }
        if isNew { return draft != ProxyDraft() }
        guard let saved = model.proxies.first(where: { $0.id == draft.id }) else { return false }
        return draft != ProxyDraft(proxy: saved)
    }

    private func requestDraftSwitch(_ target: PendingDraftSwitch) {
        if case let .select(proxy) = target, !isNew, draft?.id == proxy.id { return }
        if isDirty {
            pendingDraftSwitch = target
        } else {
            applyDraftSwitch(target)
        }
    }

    private func endpointMatchesSaved(_ draft: ProxyDraft) -> Bool {
        guard let id = draft.id,
              let saved = model.proxies.first(where: { $0.id == id })
        else { return true }
        return draft.host.trimmingCharacters(in: .whitespacesAndNewlines)
            .caseInsensitiveCompare(saved.host.trimmingCharacters(in: .whitespacesAndNewlines)) == .orderedSame
            && draft.parsedPort == saved.port
    }

    private func applyDraftSwitch(_ target: PendingDraftSwitch) {
        switch target {
        case .newDraft:
            model.clearProxyTestReport(forKey: "draft")
            draft = ProxyDraft()
            isNew = true
        case let .select(proxy):
            draft = ProxyDraft(proxy: proxy)
            isNew = false
        case let .fix(proxy):
            fixProxyId = proxy.id
            var next = ProxyDraft(proxy: proxy)
            next.preserveStoredCredentials = false
            draft = next
            isNew = false
            focusedField = .username
        }
        confirmingDelete = nil
        quickPasteText = ""
        quickPasteError = false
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
        .onAppear {
            consumePendingFix()
            model.noteProxyDraftDirty(isDirty)
        }
        .onDisappear { model.noteProxyDraftDirty(false) }
        .onChange(of: isDirty) { _, dirty in model.noteProxyDraftDirty(dirty) }
        .onChange(of: draft.map { ProbeInvalidationKey(id: $0.id, fingerprint: $0.probeFingerprint) }) { oldKey, newKey in
            if let oldKey, let newKey, oldKey.id == newKey.id, oldKey.fingerprint != newKey.fingerprint {
                model.clearProxyTestReport(forKey: newKey.id ?? "draft")
            }
        }
        .onChange(of: draft.map { "\($0.id ?? "")|\($0.host)|\($0.port)" }) { _, _ in
            if var current = draft, current.preserveStoredCredentials, !endpointMatchesSaved(current) {
                current.preserveStoredCredentials = false
                draft = current
            }
        }
        .onChange(of: model.pendingFixProxyId) { _, _ in consumePendingFix() }
        .onChange(of: model.saveDraftSequence) { _, _ in
            guard model.hasDirtyProxyDraft, let draft, draft.input != nil, model.serverState.isRunning else { return }
            if draft.clearsStoredCredentials {
                confirmingCredentialLoss = true
            } else {
                Task { await commit() }
            }
        }
        .confirmationDialog(
            "Discard unsaved proxy edits?",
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
            Text("You have unsaved changes in the proxy editor. Switching now drops them.")
        }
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
        requestDraftSwitch(.fix(proxy))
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
                    requestDraftSwitch(.newDraft)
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
                        .foregroundStyle(Palette.accentInk)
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
            requestDraftSwitch(.select(proxy))
        } label: {
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: "network")
                    .foregroundStyle(isSelected ? Palette.accentInk : Palette.textDim)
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
                    HStack(spacing: 5) {
                        if let report = model.proxyTestReports[proxy.id] {
                            Circle()
                                .fill(report.ok ? Palette.live : Palette.failed)
                                .frame(width: 6, height: 6)
                        }
                        Text("\(proxy.hasCredentials ? "Credentials stored" : "No credentials") · \(users.count) \(users.count == 1 ? "profile" : "profiles")")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .help(users.isEmpty ? "Not attached to a profile" : users.map(\.name).joined(separator: ", "))
                    }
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
                requestDraftSwitch(.select(proxy))
            }
            Button("Test proxy", systemImage: "network.badge.shield.half.filled") {
                Task { await model.testProxy(id: proxy.id) }
            }
            .disabled(!model.serverState.isRunning || model.busy.contains("proxy-test"))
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
                        .font(.system(size: 11))
                        .foregroundStyle(Palette.failedInk)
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
                    testResultCard(draft)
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

    @ViewBuilder
    private func testResultCard(_ draft: Binding<ProxyDraft>) -> some View {
        let key = draft.wrappedValue.id ?? "draft"
        if let report = model.proxyTestReports[key] {
            let tint: Color = report.ok ? Palette.live : (report.tunnelOk ? Palette.starting : Palette.failed)
            let icon = report.ok
                ? "checkmark.shield.fill"
                : (report.tunnelOk ? "exclamationmark.triangle.fill" : "xmark.shield.fill")
            let stageTitle: String = switch report.stage {
            case "ok": "Proxy verified"
            case "auth": "Authentication failed"
            case "tunnel": "Tunnel handshake failed"
            case "egress": "Tunnel connected · exit IP lookup failed"
            case "expectations": "Exit mismatch"
            case "tcp": "TCP unreachable"
            default: "Proxy check failed"
            }

            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    Image(systemName: icon)
                        .foregroundStyle(tint)
                    Text(stageTitle)
                        .font(Typo.value)
                        .foregroundStyle(Palette.text)
                    Spacer(minLength: 8)
                    if let tcpMs = report.tcpMs {
                        Text("TCP \(tcpMs) ms · Total \(report.totalMs) ms")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                    } else {
                        Text("\(report.totalMs) ms")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.textDim)
                    }
                    Button {
                        model.clearProxyTestReport(forKey: key)
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(Palette.textDim)
                    }
                    .buttonStyle(.plain)
                    .help("Dismiss test result")
                }

                Text(report.message)
                    .font(Typo.small)
                    .foregroundStyle(Palette.textDim)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)

                HStack(spacing: 8) {
                    probePill("TCP", ok: report.tcpOk)
                    probePill(report.authUsed ? "Tunnel + Auth" : "Tunnel", ok: report.tunnelOk)
                    if let matched = report.expectationsMatched {
                        probePill("Expectations", ok: matched)
                    }
                    if let rawClass = report.ipClass ?? report.egress?.ipClass {
                        ipClassPill(rawClass)
                    }
                }

                if let egress = report.egress {
                    let loc = [egress.city, egress.country]
                        .compactMap { $0 }
                        .filter { !$0.isEmpty }
                        .joined(separator: ", ")
                    HStack(spacing: 12) {
                        Text("Exit \(egress.ip)")
                            .font(Typo.monoSmall)
                            .foregroundStyle(Palette.text)
                            .textSelection(.enabled)
                        if !loc.isEmpty {
                            Text(loc)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                        }
                        if let tz = egress.timezone, !tz.isEmpty {
                            Text(tz)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.accentInk)
                        }
                        if let asn = egress.asn, !asn.isEmpty {
                            Text(asn)
                                .font(Typo.small)
                                .foregroundStyle(Palette.textFaint)
                                .lineLimit(1)
                        }
                    }
                }

                if let wire = report.wire {
                    HStack(spacing: 10) {
                        if let tls = wire.tlsVersion, !tls.isEmpty {
                            Text(tls)
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textDim)
                        }
                        if let alpn = wire.alpnProtocol, !alpn.isEmpty {
                            Text(alpn.uppercased())
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textDim)
                        }
                        if let rtt = wire.roundTripMs {
                            Text("RTT \(rtt) ms")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textDim)
                        }
                        if let ja4 = wire.echoJa4, !ja4.isEmpty {
                            Text("JA4 \(ja4)")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textFaint)
                                .lineLimit(1)
                                .textSelection(.enabled)
                        }
                        if wire.multiHopRttSuspect {
                            Text("MULTI-HOP RTT SUSPECT")
                                .font(.system(size: 9, weight: .bold, design: .monospaced))
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Palette.starting.opacity(0.16), in: Capsule())
                                .foregroundStyle(Palette.startingInk)
                        }
                    }
                }

                HStack(spacing: 8) {
                    if let country = report.egress?.country,
                       !country.isEmpty,
                       draft.wrappedValue.expectedCountry.trimmingCharacters(in: .whitespacesAndNewlines).caseInsensitiveCompare(country) != .orderedSame {
                        Button("Use \(country) as expected country") {
                            draft.wrappedValue.expectedCountry = country
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                    }
                    if report.stage == "tunnel" && report.message.contains("HTTP CONNECT") && draft.wrappedValue.kind == .socks5 {
                        Button("Switch to HTTP CONNECT") {
                            draft.wrappedValue.kind = .http
                            draft.wrappedValue.socksRemoteDns = false
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                    } else if report.stage == "tunnel" && report.message.contains("SOCKS5") && draft.wrappedValue.kind == .http {
                        Button("Switch to SOCKS5") {
                            draft.wrappedValue.kind = .socks5
                            draft.wrappedValue.socksRemoteDns = true
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                    }
                }
            }
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(tint.opacity(0.08))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(tint.opacity(0.35), lineWidth: 1)
                    )
            )
        }
    }

    private func probePill(_ label: String, ok: Bool) -> some View {
        let tint = ok ? Palette.live : Palette.failed
        return HStack(spacing: 4) {
            Image(systemName: ok ? "checkmark.circle.fill" : "xmark.circle.fill")
                .font(.system(size: 10))
            Text(label)
                .font(Typo.small)
        }
        .foregroundStyle(tint)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(
            Capsule().fill(tint.opacity(0.12))
        )
    }

    private func ipClassPill(_ raw: String) -> some View {
        let (label, tint): (String, Color) = switch raw {
        case "residential_or_isp": ("Residential / ISP", Palette.live)
        case "mobile": ("Mobile Carrier", Palette.live)
        case "cgnat": ("Carrier CGNAT", Palette.starting)
        case "hosting": ("Hosting / Datacenter", Palette.starting)
        case "vpn_or_proxy": ("VPN / Proxy", Palette.failed)
        case "tor": ("Tor Exit", Palette.failed)
        case "bogon_or_private": ("Private / Loopback", Palette.textDim)
        default: (raw, Palette.textDim)
        }
        return HStack(spacing: 4) {
            Image(systemName: "shield.lefthalf.filled")
                .font(.system(size: 9))
            Text(label)
                .font(Typo.small)
        }
        .foregroundStyle(tint)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(Capsule().fill(tint.opacity(0.14)))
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
                            .foregroundStyle(Palette.failedInk)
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
                            draft.wrappedValue.socksRemoteDns = (newKind == .socks5)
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
        let sameEndpoint = endpointMatchesSaved(draft.wrappedValue)
        let typingReplacement = !draft.wrappedValue.username.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !draft.wrappedValue.password.isEmpty
        let keepingStored = hadStored && sameEndpoint && draft.wrappedValue.preserveStoredCredentials && !typingReplacement
        return VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Credentials")
            Card {
                VStack(alignment: .leading, spacing: 9) {
                    if hadStored {
                        Toggle("Keep stored credentials on save & test", isOn: draft.preserveStoredCredentials)
                            .toggleStyle(.switch)
                            .tint(Palette.accent)
                            .font(Typo.body)
                            .foregroundStyle(Palette.text)
                            .disabled(typingReplacement || !sameEndpoint)
                    }

                    FieldRow(label: "Username") {
                        MonoField(
                            placeholder: keepingStored ? "stored (leave blank to keep)" : "none",
                            text: draft.username
                        )
                            .accessibilityLabel("Proxy username")
                            .frame(maxWidth: 320)
                            .focused($focusedField, equals: .username)
                    }

                    FieldRow(label: "Password") {
                        SecureMonoField(
                            placeholder: keepingStored ? "stored (leave blank to keep)" : (hadStored ? "blank removes it" : "none"),
                            text: draft.password
                        )
                        .accessibilityLabel("Proxy password")
                        .frame(maxWidth: 320)
                        .focused($focusedField, equals: .password)
                    }

                    if hadStored {
                        if keepingStored {
                            Text("Stored username and password cannot be displayed, but will be preserved when saving or testing. Type a new pair above to replace them, or turn off the toggle to remove them.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        } else if !sameEndpoint && !typingReplacement {
                            HStack(spacing: 6) {
                                Image(systemName: "exclamationmark.triangle.fill")
                                    .font(.system(size: 9))
                                Text("Host or port changed. Stored credentials are never reused for a different endpoint — enter credentials above or save without authentication.")
                                    .font(Typo.small)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            .foregroundStyle(Palette.startingInk)
                        } else if !typingReplacement {
                            HStack(spacing: 6) {
                                Image(systemName: "exclamationmark.triangle.fill")
                                    .font(.system(size: 9))
                                Text("Stored credentials will be removed when you save (after confirmation). Re-enter a username and password above to replace them instead.")
                                    .font(Typo.small)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            .foregroundStyle(Palette.startingInk)
                        } else {
                            Text("Saving will replace the stored username and password with the new values above.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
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
                Text("Start the server to save or test proxies.")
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
                    }

                    let isTesting = model.busy.contains("proxy-test")
                    Button {
                        Task { await model.testProxy(draft: draft) }
                    } label: {
                        if isTesting {
                            HStack(spacing: 6) {
                                ProgressView()
                                    .controlSize(.small)
                                Text("Testing…")
                            }
                        } else {
                            Label("Test proxy", systemImage: "network.badge.shield.half.filled")
                        }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                    .disabled(
                        !model.serverState.isRunning
                            || isTesting
                            || draft.testInput == nil
                            || (draft.id.map { model.busy.contains($0) } ?? false)
                    )
                    .help("Verify TCP, credentials, CONNECT/SOCKS5 tunnel, live exit IP, and geo expectations via the local server")
                    .accessibilityLabel("Test proxy connectivity, credentials, and exit IP")
                    .accessibilityHint("Verifies TCP, credentials, tunnel handshake, and live egress geo")
                }
            }
            HStack(spacing: 9) {
                Spacer(minLength: 8)
                Button("Cancel") {
                    if isNew {
                        model.clearProxyTestReport(forKey: "draft")
                    }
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
