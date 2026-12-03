import SwiftUI

func describe(_ error: Error) -> String {
    (error as? HollowAPIError)?.errorDescription ?? error.localizedDescription
}

struct LibraryView: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var section: Section = .proxies
    @State private var editingProxy: ProxyEditTarget?
    @State private var editingIdentity: IdentityEditTarget?
    @State private var editingPhoneProxy: PhoneProxyEditTarget?
    @State private var showScanner = false
    @State private var showHealth = false
    @State private var showAddCard = false

    enum Section: String, CaseIterable, Identifiable {
        case proxies = "Proxies", identities = "Identities", cards = "Cards", archives = "Archives"
        var id: String { rawValue }
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    SampleBanner()
                    Picker("Section", selection: $section.animation(.snappy)) {
                        ForEach(Section.allCases) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)

                    switch section {
                    case .proxies:
                        PhoneProxiesSection(edit: { editingPhoneProxy = $0 })
                        ProxiesPane(edit: { editingProxy = $0 })
                    case .identities: IdentitiesPane(edit: { editingIdentity = $0 })
                    case .cards: SavedCardsPane(onAddCard: { showAddCard = true })
                    case .archives: ArchivesPane()
                    }
                }
                .padding(.horizontal, 18)
                .padding(.bottom, 28)
                .frame(maxWidth: 760)
                .frame(maxWidth: .infinity)
            }
            .background(HollowBackdrop())
            .navigationTitle("Library")
            .refreshable { await store.refresh() }
            .toolbar {
                if section == .proxies {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button { showHealth = true } label: {
                            Label("Proxy health", systemImage: "stethoscope")
                        }
                    }
                }
                if section != .archives {
                    ToolbarItem(placement: .topBarTrailing) {
                        if section == .proxies {
                            Menu {
                                Button { editingPhoneProxy = PhoneProxyEditTarget(proxy: nil) } label: {
                                    Label("Proxy on this iPhone", systemImage: "iphone")
                                }
                                Button { editingProxy = ProxyEditTarget(proxy: nil) } label: {
                                    Label("Proxy on the server", systemImage: "server.rack")
                                }
                                Divider()
                                Button { showScanner = true } label: {
                                    Label("Scan QR code", systemImage: "qrcode.viewfinder")
                                }
                            } label: {
                                Label("New proxy", systemImage: "plus")
                            }
                        } else if section == .cards {
                            Button { showAddCard = true } label: {
                                Label("Add card", systemImage: "plus")
                            }
                        } else {
                            Button { editingIdentity = IdentityEditTarget(identity: nil) } label: {
                                Label("New identity", systemImage: "plus")
                            }
                        }
                    }
                }
            }
            .sheet(item: $editingProxy) { ProxyEditorSheet(existing: $0.proxy) }
            .sheet(item: $editingIdentity) { IdentityEditorSheet(existing: $0.identity) }
            .sheet(item: $editingPhoneProxy) { PhoneProxyEditorSheet(existing: $0.proxy) }
            .sheet(isPresented: $showHealth) { ProxyHealthSheet() }
            .sheet(isPresented: $showAddCard) { AddSavedCardSheet() }
            .fullScreenCover(isPresented: $showScanner) { PairingScannerSheet() }
        }
    }
}

struct ProxyEditTarget: Identifiable {
    let id = UUID()
    let proxy: ProxyView?
}

struct IdentityEditTarget: Identifiable {
    let id = UUID()
    let identity: GeoIdentity?
}

// MARK: - Proxies

private struct ProxiesPane: View {
    @Environment(WorkspaceStore.self) private var store
    let edit: (ProxyEditTarget) -> Void
    @State private var reports: [String: ProxyTestReport] = [:]
    @State private var testing: Set<String> = []
    @State private var error: String?
    @State private var pendingDelete: ProxyView?
    @State private var phoneLogins: Set<String> = []

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "On the server", trailing: "\(store.proxies.count)")
                .padding(.top, 8)
            if let error { ErrorBanner(message: error) { self.error = nil } }
            if store.proxies.isEmpty {
                EmptyStateView(icon: "network", title: "No proxies yet",
                               message: "Add an HTTP, SOCKS5 or WireGuard proxy and attach it to any profile.")
                    .card(padding: 0)
            }
            ForEach(store.proxies) { p in
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 12) {
                        Image(systemName: p.kind == .wireGuard ? "lock.trianglebadge.exclamationmark" : "network")
                            .font(.body.weight(.semibold))
                            .foregroundStyle(Palette.accent)
                            .frame(width: 38, height: 38)
                            .background(Palette.accent.opacity(0.13), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                        VStack(alignment: .leading, spacing: 3) {
                            Text(p.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                            Text("\(p.host):\(String(p.port))").font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                        }
                        Spacer()
                        PillBadge(text: p.kind.label.uppercased())
                    }
                    HStack(spacing: 6) {
                        if p.hasCredentials { PillBadge(text: "AUTH", tint: Palette.textSecondary) }
                        if p.hasCredentials, phoneLogins.contains(p.id) { PillBadge(text: "IPHONE LOGIN", tint: Palette.live) }
                        if let c = p.expectedCountry, !c.isEmpty { PillBadge(text: c.uppercased(), tint: Palette.textSecondary) }
                        let users = store.profiles.filter { $0.proxyId == p.id }.count
                        if users > 0 { PillBadge(text: "\(users) PROFILE\(users == 1 ? "" : "S")", tint: Palette.live) }
                        Spacer()
                        Button { test(p) } label: {
                            if testing.contains(p.id) { ProgressView().controlSize(.small) }
                            else { Label("Test", systemImage: "bolt.horizontal") }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                        .disabled(testing.contains(p.id))
                    }
                    if let r = reports[p.id] {
                        ProxyReportCard(report: r)
                            .transition(.opacity.combined(with: .scale(scale: 0.98, anchor: .top)))
                    }
                }
                .card(padding: 14)
                .contentShape(Rectangle())
                .onTapGesture { edit(ProxyEditTarget(proxy: p)) }
                .contextMenu {
                    Button { edit(ProxyEditTarget(proxy: p)) } label: { Label("Edit", systemImage: "pencil") }
                    Button { test(p) } label: { Label("Test", systemImage: "bolt.horizontal") }
                    if phoneLogins.contains(p.id) {
                        Button { forgetPhoneLogin(p) } label: { Label("Forget iPhone login", systemImage: "key.slash") }
                    }
                    Button(role: .destructive) { pendingDelete = p } label: { Label("Delete", systemImage: "trash") }
                }
            }
        }
        .onAppear(perform: loadPhoneLogins)
        .onChange(of: store.proxies) { loadPhoneLogins() }
        .confirmationDialog("Delete \(pendingDelete?.name ?? "proxy")?", isPresented: Binding(
            get: { pendingDelete != nil }, set: { if !$0 { pendingDelete = nil } }
        ), titleVisibility: .visible) {
            Button("Delete", role: .destructive) {
                guard let p = pendingDelete else { return }
                Task {
                    do { try await store.deleteProxy(id: p.id) } catch { self.error = describe(error) }
                }
            }
        } message: {
            Text("Profiles using it will connect directly until you pick another proxy.")
        }
    }

    private func loadPhoneLogins() {
        phoneLogins = Set(store.proxies.filter {
            $0.hasCredentials && ProxyCredentialStore.read(proxyId: $0.id, scope: store.phoneScope) != nil
        }.map(\.id))
    }

    private func forgetPhoneLogin(_ p: ProxyView) {
        ProxyCredentialStore.delete(proxyId: p.id, scope: store.phoneScope)
        withAnimation(.snappy) { _ = phoneLogins.remove(p.id) }
        UINotificationFeedbackGenerator().notificationOccurred(.success)
    }

    private func test(_ p: ProxyView) {
        testing.insert(p.id)
        Task {
            do {
                let r = try await store.testProxy(id: p.id)
                withAnimation(.snappy) { reports[p.id] = r }
                UINotificationFeedbackGenerator().notificationOccurred(r.ok ? .success : .warning)
            } catch { self.error = describe(error) }
            testing.remove(p.id)
        }
    }
}

struct ProxyReportCard: View {
    let report: ProxyTestReport

    var body: some View {
        let tint = report.ok ? Palette.live : Palette.failed
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                Image(systemName: report.ok ? "checkmark.circle.fill" : "xmark.circle.fill").foregroundStyle(tint)
                Text(report.ok ? "REACHABLE" : "FAILED AT \(report.stage.uppercased())")
                    .font(Typo.label).tracking(1).foregroundStyle(tint)
                Spacer()
                Text("\(report.totalMs) ms").font(Typo.monoSmall).foregroundStyle(Palette.textSecondary)
            }
            HStack(spacing: 14) {
                stage("TCP", report.tcpOk, report.tcpMs.map { "\($0) ms" })
                stage("Tunnel", report.tunnelOk, nil)
                stage("Auth", report.authUsed, nil)
                if let m = report.expectationsMatched { stage("Match", m, nil) }
            }
            if let e = report.egress {
                VStack(spacing: 6) {
                    FactRow(label: "Exit IP", value: e.ip)
                    if let place = [e.city, e.country].compactMap({ $0 }).joined(separator: ", ").nilIfEmpty {
                        FactRow(label: "Location", value: place, mono: false)
                    }
                    if let asn = e.asn { FactRow(label: "ASN", value: asn) }
                }
            }
            Text(report.message).font(Typo.caption).foregroundStyle(Palette.textSecondary)
        }
        .padding(12)
        .background(tint.opacity(0.07), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.medium, style: .continuous).strokeBorder(tint.opacity(0.28)))
    }

    private func stage(_ label: String, _ ok: Bool, _ detail: String?) -> some View {
        HStack(spacing: 4) {
            Image(systemName: ok ? "checkmark" : "minus").font(.caption2.weight(.bold))
                .foregroundStyle(ok ? Palette.live : Palette.textTertiary)
            Text(label).font(Typo.caption).foregroundStyle(Palette.textSecondary)
            if let detail { Text(detail).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary) }
        }
    }
}

extension String {
    var nilIfEmpty: String? { isEmpty ? nil : self }
}

struct ProxyEditorSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let existing: ProxyView?

    @State private var name = ""
    @State private var kind: ProxyKind = .http
    @State private var host = ""
    @State private var port = ""
    @State private var username = ""
    @State private var password = ""
    @State private var keepCredentials = true
    @State private var remoteDns = true
    @State private var expectedCountry = ""
    @State private var expectedIp = ""
    @State private var report: ProxyTestReport?
    @State private var working = false
    @State private var testing = false
    @State private var error: String?

    private var valid: Bool {
        !name.trimmingCharacters(in: .whitespaces).isEmpty && !host.trimmingCharacters(in: .whitespaces).isEmpty
            && (Int(port).map { (1...65535).contains($0) } ?? false)
    }

    private var input: ProxyInput {
        let changingCreds = !(existing?.hasCredentials ?? false) || !keepCredentials
        return ProxyInput(
            name: name.trimmingCharacters(in: .whitespaces), kind: kind,
            host: host.trimmingCharacters(in: .whitespaces), port: Int(port) ?? 0,
            username: changingCreds ? username.nilIfEmpty : nil,
            password: changingCreds ? password.nilIfEmpty : nil,
            socksRemoteDns: kind == .socks5 ? remoteDns : false,
            expectedCountry: expectedCountry.trimmingCharacters(in: .whitespaces).uppercased().nilIfEmpty,
            expectedIp: expectedIp.trimmingCharacters(in: .whitespaces).nilIfEmpty,
            preserveCredentials: existing?.hasCredentials == true && keepCredentials)
    }

    var body: some View {
        NavigationStack {
            Form {
                if store.isSample {
                    SwiftUI.Section { SampleBanner() }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
                SwiftUI.Section("Proxy") {
                    TextField("Name", text: $name)
                    Picker("Type", selection: $kind) {
                        ForEach(ProxyKind.allCases) { Text($0.label).tag($0) }
                    }
                    .onChange(of: kind) { _, newKind in
                        remoteDns = (newKind == .socks5)
                    }
                    TextField("Host", text: $host)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                        .font(Typo.mono)
                    TextField("Port", text: $port).keyboardType(.numberPad).font(Typo.mono)
                    if kind == .socks5 { Toggle("Resolve DNS through proxy", isOn: $remoteDns) }
                }
                SwiftUI.Section {
                    if existing?.hasCredentials == true {
                        Toggle("Keep saved username and password", isOn: $keepCredentials)
                    }
                    if existing?.hasCredentials != true || !keepCredentials {
                        TextField("Username", text: $username)
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                        SecureField("Password", text: $password)
                    }
                } header: { Text("Sign-in") } footer: {
                    Text("Passwords are stored encrypted on your server and never sent back to this phone.")
                }
                SwiftUI.Section {
                    TextField("Expected country (e.g. DE)", text: $expectedCountry)
                        .textInputAutocapitalization(.characters).autocorrectionDisabled()
                    TextField("Expected exit IP", text: $expectedIp)
                        .keyboardType(.numbersAndPunctuation).autocorrectionDisabled().font(Typo.mono)
                } header: { Text("Expectations") } footer: {
                    Text("A test warns you when the exit doesn't match.")
                }
                SwiftUI.Section {
                    Button { test() } label: {
                        HStack {
                            Label("Test connection", systemImage: "bolt.horizontal")
                            Spacer()
                            if testing { ProgressView() }
                        }
                    }
                    .disabled(!valid || testing)
                    if let report {
                        ProxyReportCard(report: report)
                            .listRowInsets(EdgeInsets(top: 8, leading: 8, bottom: 8, trailing: 8))
                    }
                }
                if let error {
                    SwiftUI.Section { ErrorBanner(message: error) }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
                if let existing {
                    SwiftUI.Section {
                        Button("Delete proxy", role: .destructive) {
                            Task {
                                do { try await store.deleteProxy(id: existing.id); dismiss() }
                                catch { self.error = describe(error) }
                            }
                        }
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle(existing == nil ? "New proxy" : "Edit proxy")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if working { ProgressView() } else {
                        Button("Save") { save() }.fontWeight(.semibold).disabled(!valid)
                    }
                }
            }
            .onAppear(perform: load)
        }
        .tint(Palette.accent)
    }

    private func load() {
        guard let p = existing else { return }
        name = p.name; kind = p.kind; host = p.host; port = String(p.port)
        remoteDns = p.socksRemoteDns; expectedCountry = p.expectedCountry ?? ""; expectedIp = p.expectedIp ?? ""
    }

    private func test() {
        testing = true; error = nil
        Task {
            do {
                let r: ProxyTestReport
                if let existing, existing.hasCredentials, keepCredentials {
                    r = try await store.testProxy(id: existing.id)
                } else {
                    r = try await store.testProxyDraft(input)
                }
                withAnimation(.snappy) { report = r }
                UINotificationFeedbackGenerator().notificationOccurred(r.ok ? .success : .warning)
            } catch { self.error = describe(error) }
            testing = false
        }
    }

    private func save() {
        working = true; error = nil
        Task {
            do {
                try await store.saveProxy(id: existing?.id, input: input)
                UINotificationFeedbackGenerator().notificationOccurred(.success)
                dismiss()
            } catch { self.error = describe(error) }
            working = false
        }
    }
}

// MARK: - Identities

private struct IdentitiesPane: View {
    @Environment(WorkspaceStore.self) private var store
    let edit: (IdentityEditTarget) -> Void
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Identities", trailing: "\(store.identities.count)")
            Text("Time zone, languages, location and OS a profile presents to websites.")
                .font(Typo.small).foregroundStyle(Palette.textSecondary)
            if let error { ErrorBanner(message: error) { self.error = nil } }
            if store.identities.isEmpty {
                EmptyStateView(icon: "globe.europe.africa", title: "No identities yet",
                               message: "Start from a city preset and attach it to a profile.")
                    .card(padding: 0)
            }
            ForEach(store.identities) { i in
                HStack(spacing: 12) {
                    Text(flag(for: i))
                        .font(.system(size: 26))
                        .frame(width: 44, height: 44)
                        .background(Palette.elevated, in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                    VStack(alignment: .leading, spacing: 3) {
                        Text(i.cityLabel).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                        Text("\(i.timezone) · \(i.offsetLabel)").font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                        HStack(spacing: 6) {
                            PillBadge(text: i.language.uppercased(), tint: Palette.textSecondary)
                            PillBadge(text: i.claimedOs.label.uppercased(), tint: Palette.textSecondary)
                        }
                        .padding(.top, 2)
                    }
                    Spacer()
                    let users = store.profiles.filter { $0.identityId == i.id }.count
                    if users > 0 {
                        Text("\(users)")
                            .font(Typo.mono.weight(.semibold)).foregroundStyle(Palette.live)
                            .padding(.horizontal, 8).padding(.vertical, 4)
                            .background(Capsule().fill(Palette.live.opacity(0.12)))
                    }
                    Image(systemName: "chevron.right").font(.caption).foregroundStyle(Palette.textTertiary)
                }
                .card(padding: 14)
                .contentShape(Rectangle())
                .onTapGesture { edit(IdentityEditTarget(identity: i)) }
                .contextMenu {
                    Button { edit(IdentityEditTarget(identity: i)) } label: { Label("Edit", systemImage: "pencil") }
                    Button(role: .destructive) {
                        Task { do { try await store.deleteIdentity(id: i.id) } catch { self.error = describe(error) } }
                    } label: { Label("Delete", systemImage: "trash") }
                }
            }
        }
    }

    private func flag(for i: GeoIdentity) -> String {
        IdentityPreset.all.first { $0.input.timezone == i.timezone }?.flag ?? "🌐"
    }
}

struct IdentityEditorSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let existing: GeoIdentity?

    @State private var input = IdentityPreset.all[0].input
    @State private var languages = ""
    @State private var latitude = ""
    @State private var longitude = ""
    @State private var working = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                if store.isSample {
                    SwiftUI.Section { SampleBanner() }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
                SwiftUI.Section("Start from a city") {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(IdentityPreset.all) { p in
                                let on = p.input.timezone == input.timezone && p.input.language == input.language
                                Button { apply(p.input) } label: {
                                    HStack(spacing: 6) {
                                        Text(p.flag)
                                        Text(p.title).font(Typo.small.weight(.medium))
                                    }
                                    .padding(.horizontal, 12).padding(.vertical, 8)
                                    .foregroundStyle(on ? Palette.accent : Palette.text)
                                    .background(Capsule().fill(on ? Palette.accent.opacity(0.15) : Palette.elevated))
                                    .overlay(Capsule().strokeBorder(on ? Palette.accent.opacity(0.5) : Palette.stroke))
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(.vertical, 4)
                    }
                    .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                }
                SwiftUI.Section("Time & language") {
                    TextField("Time zone (e.g. Europe/Berlin)", text: $input.timezone)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().font(Typo.mono)
                    Stepper("UTC offset: \(offsetLabel)", value: $input.timezoneOffsetMinutes, in: -720...840, step: 30)
                    TextField("Primary language", text: $input.language)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().font(Typo.mono)
                    TextField("Accepted languages, comma separated", text: $languages)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().font(Typo.mono)
                }
                SwiftUI.Section("Location") {
                    TextField("Latitude", text: $latitude).keyboardType(.numbersAndPunctuation).font(Typo.mono)
                    TextField("Longitude", text: $longitude).keyboardType(.numbersAndPunctuation).font(Typo.mono)
                }
                SwiftUI.Section("Device") {
                    Picker("Claimed OS", selection: $input.claimedOs) {
                        ForEach(ClaimedOs.allCases) { Text($0.label).tag($0) }
                    }
                    .pickerStyle(.segmented)
                }
                if let error {
                    SwiftUI.Section { ErrorBanner(message: error) }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
                if let existing {
                    SwiftUI.Section {
                        Button("Delete identity", role: .destructive) {
                            Task {
                                do { try await store.deleteIdentity(id: existing.id); dismiss() }
                                catch { self.error = describe(error) }
                            }
                        }
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle(existing == nil ? "New identity" : "Edit identity")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if working { ProgressView() } else {
                        Button("Save") { save() }.fontWeight(.semibold).disabled(!valid)
                    }
                }
            }
            .onAppear { apply(existing?.input ?? IdentityPreset.all[0].input) }
        }
        .tint(Palette.accent)
    }

    private var offsetLabel: String {
        let m = input.timezoneOffsetMinutes
        return String(format: "%@%02d:%02d", m < 0 ? "−" : "+", abs(m) / 60, abs(m) % 60)
    }

    private var valid: Bool {
        guard let lat = Double(latitude), let lon = Double(longitude) else { return false }
        return (-90...90).contains(lat) && (-180...180).contains(lon) && !input.timezone.isEmpty && !input.language.isEmpty
    }

    private func apply(_ i: IdentityInput) {
        withAnimation(.snappy) {
            input = i
            languages = i.languages.joined(separator: ", ")
            latitude = String(i.latitude)
            longitude = String(i.longitude)
        }
    }

    private func save() {
        var final = input
        final.languages = languages.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        if final.languages.isEmpty { final.languages = [final.language] }
        final.latitude = Double(latitude) ?? 0
        final.longitude = Double(longitude) ?? 0
        working = true; error = nil
        Task {
            do {
                try await store.saveIdentity(id: existing?.id, input: final)
                UINotificationFeedbackGenerator().notificationOccurred(.success)
                dismiss()
            } catch { self.error = describe(error) }
            working = false
        }
    }
}

// MARK: - Archives

private struct ArchivesPane: View {
    @Environment(WorkspaceStore.self) private var store
    @State private var exportProfile: String = ""
    @State private var path = ""
    @State private var inspected: ArchiveInspectView?
    @State private var working: String?
    @State private var error: String?
    @State private var notice: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            if let error { ErrorBanner(message: error) { self.error = nil } }
            if let notice {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.circle.fill").foregroundStyle(Palette.live)
                    Text(notice).font(Typo.small).foregroundStyle(Palette.text)
                    Spacer()
                }
                .padding(12)
                .background(Palette.live.opacity(0.10), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
            }

            VStack(alignment: .leading, spacing: 12) {
                SectionLabel(text: "Export a profile")
                Text("Packs a profile's browser data into an archive on your server.")
                    .font(Typo.small).foregroundStyle(Palette.textSecondary)
                HStack {
                    Picker("Profile", selection: $exportProfile) {
                        ForEach(store.profiles) { Text($0.name).tag($0.id) }
                    }
                    .labelsHidden()
                    Spacer()
                    Button { export() } label: {
                        if working == "export" { ProgressView().controlSize(.small) }
                        else { Label("Export", systemImage: "square.and.arrow.up") }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
                    .disabled(exportProfile.isEmpty || working != nil)
                }
            }
            .card()

            if !store.exports.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    SectionLabel(text: "Exported this session", trailing: "\(store.exports.count)")
                    ForEach(Array(store.exports.enumerated()), id: \.offset) { _, e in
                        HStack(spacing: 10) {
                            Image(systemName: "archivebox.fill").foregroundStyle(Palette.accent)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(e.path).font(Typo.monoSmall).foregroundStyle(Palette.text).lineLimit(2).truncationMode(.middle)
                                Text("\(store.profile(e.sourceProfileId)?.name ?? e.sourceProfileId) · \(ByteCountFormatter.string(fromByteCount: Int64(e.bytes), countStyle: .file))")
                                    .font(Typo.caption).foregroundStyle(Palette.textTertiary)
                            }
                            Spacer()
                            Button { UIPasteboard.general.string = e.path; flash("Path copied") } label: {
                                Image(systemName: "doc.on.doc")
                            }
                            .buttonStyle(.plain).foregroundStyle(Palette.textSecondary)
                            .accessibilityLabel("Copy path")
                            Button { path = e.path } label: { Image(systemName: "arrow.down.to.line") }
                                .buttonStyle(.plain).foregroundStyle(Palette.textSecondary)
                                .accessibilityLabel("Use for import")
                        }
                        .card(padding: 12)
                    }
                }
            }

            VStack(alignment: .leading, spacing: 12) {
                SectionLabel(text: "Import an archive")
                Text("Type the archive's path on the server. Inspect it first to see what's inside.")
                    .font(Typo.small).foregroundStyle(Palette.textSecondary)
                TextField("/path/on/server/profile.hollow", text: $path)
                    .font(Typo.mono)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                    .padding(12)
                    .background(Palette.inset, in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: Radius.medium, style: .continuous).strokeBorder(Palette.stroke))
                HStack(spacing: 10) {
                    Button { inspect() } label: {
                        if working == "inspect" { ProgressView().controlSize(.small) } else { Label("Inspect", systemImage: "magnifyingglass") }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.text, compact: true, fullWidth: true))
                    Button { importIt() } label: {
                        if working == "import" { ProgressView().controlSize(.small) } else { Label("Import", systemImage: "square.and.arrow.down") }
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true, fullWidth: true))
                }
                .disabled(path.trimmingCharacters(in: .whitespaces).isEmpty || working != nil)

                if let i = inspected {
                    VStack(spacing: 8) {
                        FactRow(label: "Profile", value: i.profileName, mono: false)
                        FactRow(label: "Files", value: "\(i.fileCount)")
                        FactRow(label: "Identity included", value: i.hasIdentity ? "Yes" : "No", mono: false)
                        FactRow(label: "Proxy required", value: i.proxyRequired ? "Yes" : "No", mono: false)
                        FactRow(label: "Manifest", value: "v\(i.manifestVersion)")
                    }
                    .padding(12)
                    .background(Palette.inset, in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                    .transition(.opacity)
                }
            }
            .card()

            Label("Archives are unsigned. A checksum verifies integrity, not the source or trustworthiness of an archive.",
                  systemImage: "exclamationmark.shield")
                .font(Typo.caption).foregroundStyle(Palette.textTertiary)
        }
        .onAppear { if exportProfile.isEmpty { exportProfile = store.profiles.first?.id ?? "" } }
    }

    private func flash(_ text: String) {
        withAnimation { notice = text }
        Task {
            try? await Task.sleep(for: .seconds(2.5))
            withAnimation { if notice == text { notice = nil } }
        }
    }

    private func export() {
        working = "export"; error = nil
        Task {
            do {
                let e = try await store.exportArchive(profileId: exportProfile)
                flash("Exported to \(e.path)")
            } catch { self.error = describe(error) }
            working = nil
        }
    }

    private func inspect() {
        working = "inspect"; error = nil
        Task {
            do {
                let i = try await store.inspectArchive(path: path.trimmingCharacters(in: .whitespaces))
                withAnimation { inspected = i }
            } catch { self.error = describe(error) }
            working = nil
        }
    }

    private func importIt() {
        working = "import"; error = nil
        Task {
            do {
                let p = try await store.importArchive(path: path.trimmingCharacters(in: .whitespaces))
                flash("Imported as \(p.name)")
                inspected = nil
            } catch { self.error = describe(error) }
            working = nil
        }
    }
}

// MARK: - Encrypted Saved Cards & Autofill Vault

private struct SavedCardsPane: View {
    @Environment(WorkspaceStore.self) private var store
    let onAddCard: () -> Void
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                SectionLabel(text: "Saved Cards & Presets", trailing: "\(store.autofillPresets.count)")
                Spacer()
                Button(action: onAddCard) {
                    Label("Add Card", systemImage: "plus.circle.fill")
                        .font(Typo.caption.weight(.semibold))
                }
            }

            if let error { ErrorBanner(message: error) { self.error = nil } }

            if store.autofillPresets.isEmpty {
                VStack(spacing: 12) {
                    EmptyStateView(
                        icon: "creditcard",
                        title: "No saved cards yet",
                        message: "Save encrypted cards with optional spend caps. AI agents only ever see masked handles and require your Face ID approval before filling."
                    )
                    Button(action: onAddCard) {
                        Label("Add & Save Card", systemImage: "lock.fill")
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                    .padding(.bottom, 16)
                }
                .card(padding: 0)
            } else {
                ForEach(store.autofillPresets) { preset in
                    HStack(spacing: 12) {
                        Image(systemName: preset.kind == "card" ? "creditcard.fill" : "person.text.rectangle.fill")
                            .foregroundStyle(Palette.accent)
                            .frame(width: 36, height: 36)
                            .background(Palette.accent.opacity(0.14), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                        VStack(alignment: .leading, spacing: 3) {
                            Text(preset.label).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                            Text("\(preset.metadata.maskedSummary ?? preset.handle) · \(preset.handle)")
                                .font(Typo.monoSmall)
                                .foregroundStyle(Palette.textSecondary)
                        }
                        Spacer()
                        Button(role: .destructive) {
                            Task {
                                do { try await store.deleteCardPreset(id: preset.id) }
                                catch { self.error = describe(error) }
                            }
                        } label: {
                            Image(systemName: "trash")
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.failed, compact: true))
                    }
                    .card(padding: 14)
                }
            }

            if !store.autofillReceipts.isEmpty {
                SectionLabel(text: "Recent Face ID Fill Receipts", trailing: "\(store.autofillReceipts.count)")
                ForEach(store.autofillReceipts.prefix(6)) { r in
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(r.presetLabel).font(Typo.small.weight(.semibold)).foregroundStyle(Palette.text)
                            Text(r.origin).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary)
                        }
                        Spacer()
                        PillBadge(text: r.status.uppercased(), tint: r.status == "filled" ? Palette.live : Palette.starting)
                    }
                    .card(padding: 12)
                }
            }
        }
    }
}

private struct AddSavedCardSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss

    @State private var nickname = ""
    @State private var cardholderName = ""
    @State private var cardNumber = ""
    @State private var expMonth = ""
    @State private var expYear = ""
    @State private var cvv = ""
    @State private var billingPostal = ""
    @State private var maxAmountDollars = ""
    @State private var saving = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section("Card Details (Encrypted with XChaCha20-Poly1305)") {
                    TextField("Nickname (optional, e.g. Work Visa)", text: $nickname)
                    TextField("Cardholder name", text: $cardholderName)
                        .textContentType(.name)
                    SecureField("Card number (12–19 digits)", text: $cardNumber)
                        .keyboardType(.numberPad)
                    HStack {
                        TextField("Exp MM", text: $expMonth)
                            .keyboardType(.numberPad)
                        Divider()
                        TextField("Exp YY / YYYY", text: $expYear)
                            .keyboardType(.numberPad)
                        Divider()
                        SecureField("CVV", text: $cvv)
                            .keyboardType(.numberPad)
                    }
                    TextField("Billing postcode / ZIP (optional)", text: $billingPostal)
                }
                Section("Guardrails (Optional)") {
                    TextField("Per-fill spend cap $ (e.g. 250.00)", text: $maxAmountDollars)
                        .keyboardType(.decimalPad)
                }
                Section {
                    Button {
                        saveCard()
                    } label: {
                        HStack {
                            Spacer()
                            Label(saving ? "Saving…" : "Save Card", systemImage: "lock.fill")
                                .fontWeight(.semibold)
                            Spacer()
                        }
                    }
                    .disabled(saving)
                }
                if let error {
                    Section { ErrorBanner(message: error) }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle("Add Saved Card")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save Card") { saveCard() }
                        .fontWeight(.semibold)
                        .disabled(saving)
                }
            }
        }
    }

    private func saveCard() {
        error = nil
        let digits = cardNumber.filter(\.isNumber)
        guard digits.count >= 12 else {
            error = "Enter a valid 12 to 19 digit card number."
            return
        }
        guard let m = Int(expMonth.trimmingCharacters(in: .whitespaces)), (1...12).contains(m) else {
            error = "Enter expiry month (01–12)."
            return
        }
        let rawY = Int(expYear.trimmingCharacters(in: .whitespaces))
        let y = rawY.map { (24...99).contains($0) ? 2000 + $0 : $0 }
        guard let validY = y, (2024...2099).contains(validY) else {
            error = "Enter expiry year (e.g. 28 or 2028)."
            return
        }
        let holder = cardholderName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !holder.isEmpty else {
            error = "Enter the cardholder name."
            return
        }

        let last4 = String(digits.suffix(4))
        let resolvedLabel = nickname.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "Card •••• \(last4)"
            : nickname.trimmingCharacters(in: .whitespacesAndNewlines)
        let slugBase = resolvedLabel.lowercased().filter { $0.isLetter || $0.isNumber }
        let resolvedAlias = slugBase.isEmpty ? "card_\(last4)" : "c_\(slugBase.prefix(20))_\(last4)"
        let cents = Double(maxAmountDollars.trimmingCharacters(in: .whitespaces)).flatMap { $0 > 0 ? UInt64(($0 * 100.0).rounded()) : nil }

        saving = true
        Task {
            do {
                try await store.saveCardPreset(
                    AutofillPresetInput(
                        kind: "card",
                        alias: resolvedAlias,
                        label: resolvedLabel,
                        maxAmountCents: cents,
                        cardNumber: digits,
                        cardCvv: cvv.trimmingCharacters(in: .whitespaces).isEmpty ? nil : cvv.trimmingCharacters(in: .whitespaces),
                        cardExpMonth: m,
                        cardExpYear: validY,
                        cardholderName: holder,
                        billingPostalCode: billingPostal.trimmingCharacters(in: .whitespaces).isEmpty ? nil : billingPostal.trimmingCharacters(in: .whitespaces)
                    )
                )
                UINotificationFeedbackGenerator().notificationOccurred(.success)
                dismiss()
            } catch {
                self.error = describe(error)
            }
            saving = false
        }
    }
}
