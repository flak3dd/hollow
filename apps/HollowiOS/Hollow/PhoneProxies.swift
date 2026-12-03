import SwiftUI
import Network

// MARK: - Proxies kept only on this iPhone

/// Proxies the user defines on the phone for the on-phone browser. Details
/// live in UserDefaults, the sign-in in the Keychain. They never reach the server.
@Observable
final class PhoneProxyStore {
    static let shared = PhoneProxyStore()
    static let credentialScope = "phone"
    private static let key = "hollow.phone.proxies"

    private(set) var proxies: [ProxyView] = []

    private init() {
        if let data = UserDefaults.standard.data(forKey: Self.key),
           let list = try? JSONDecoder().decode([ProxyView].self, from: data) {
            proxies = list
        }
    }

    func proxy(_ id: String) -> ProxyView? { proxies.first { $0.id == id } }

    func credential(for id: String) -> ProxyCredential? {
        ProxyCredentialStore.read(proxyId: id, scope: Self.credentialScope)
    }

    func save(_ proxy: ProxyView, credential: ProxyCredential?) {
        var p = proxy
        if let credential, !credential.username.isEmpty {
            ProxyCredentialStore.write(credential, proxyId: p.id, scope: Self.credentialScope)
            p.hasCredentials = true
        } else if credential != nil {
            ProxyCredentialStore.delete(proxyId: p.id, scope: Self.credentialScope)
            p.hasCredentials = false
        }
        if let i = proxies.firstIndex(where: { $0.id == p.id }) { proxies[i] = p } else { proxies.append(p) }
        persist()
    }

    func delete(_ id: String) {
        ProxyCredentialStore.delete(proxyId: id, scope: Self.credentialScope)
        proxies.removeAll { $0.id == id }
        persist()
    }

    private func persist() {
        if let data = try? JSONEncoder().encode(proxies) { UserDefaults.standard.set(data, forKey: Self.key) }
    }
}

// MARK: - Route per profile

/// How a profile connects when it's opened on this iPhone.
nonisolated enum PhoneRoute: Hashable {
    case server          // the proxy attached to the profile on the server
    case phone(String)   // a proxy defined on this iPhone
    case direct

    var raw: String {
        switch self {
        case .server: "server"
        case .phone(let id): "phone:\(id)"
        case .direct: "direct"
        }
    }

    init?(raw: String) {
        if raw == "server" { self = .server }
        else if raw == "direct" { self = .direct }
        else if raw.hasPrefix("phone:") { self = .phone(String(raw.dropFirst(6))) }
        else { return nil }
    }

    private static func key(_ scope: String, _ profileId: String) -> String { "hollow.phone.route.\(scope)|\(profileId)" }

    static func saved(scope: String, profileId: String) -> PhoneRoute? {
        UserDefaults.standard.string(forKey: key(scope, profileId)).flatMap(PhoneRoute.init(raw:))
    }

    static func save(_ route: PhoneRoute, scope: String, profileId: String) {
        UserDefaults.standard.set(route.raw, forKey: key(scope, profileId))
    }
}

// MARK: - Pasted proxy lines

/// Reads the common ways providers hand out proxies:
/// `host:port`, `host:port:user:pass`, `user:pass@host:port`, `user:pass:host:port`
/// and `scheme://user:pass@host:port`.
nonisolated struct ParsedProxy: Equatable {
    var kind: ProxyKind?
    var host: String
    var port: Int
    var username: String?
    var password: String?

    static func parse(_ raw: String) -> ParsedProxy? {
        var text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !text.contains(" ") else { return nil }
        var kind: ProxyKind?
        if let r = text.range(of: "://") {
            let scheme = text[..<r.lowerBound].lowercased()
            if scheme.hasPrefix("socks") { kind = .socks5 } else if scheme.hasPrefix("http") { kind = .http } else { return nil }
            text = String(text[r.upperBound...])
            if text.hasSuffix("/") { text.removeLast() }
        }
        if let at = text.lastIndex(of: "@") {
            let creds = text[..<at], endpoint = text[text.index(after: at)...]
            let c = creds.split(separator: ":", maxSplits: 1).map(String.init)
            let e = endpoint.split(separator: ":").map(String.init)
            if e.count == 2, let port = Int(e[1]) {
                return ParsedProxy(kind: kind, host: e[0], port: port,
                                   username: c.first?.removingPercentEncoding, password: c.count > 1 ? c[1].removingPercentEncoding : nil)
            }
            // user:pass@host:port written the other way round (host:port@user:pass)
            if c.count == 2, let port = Int(c[1]), e.count == 2 {
                return ParsedProxy(kind: kind, host: c[0], port: port, username: e[0], password: e[1])
            }
            return nil
        }
        let parts = text.split(separator: ":", omittingEmptySubsequences: false).map(String.init)
        switch parts.count {
        case 2:
            guard let port = Int(parts[1]) else { return nil }
            return ParsedProxy(kind: kind, host: parts[0], port: port)
        case 4:
            if let port = Int(parts[1]) {
                return ParsedProxy(kind: kind, host: parts[0], port: port, username: parts[2], password: parts[3])
            }
            if let port = Int(parts[3]) {
                return ParsedProxy(kind: kind, host: parts[2], port: port, username: parts[0], password: parts[1])
            }
            return nil
        default:
            // A password containing ':' in host:port:user:pass
            if parts.count > 4, let port = Int(parts[1]) {
                return ParsedProxy(kind: kind, host: parts[0], port: port, username: parts[2],
                                   password: parts[3...].joined(separator: ":"))
            }
            return nil
        }
    }
}

// MARK: - Editor

struct PhoneProxyEditTarget: Identifiable {
    let id = UUID()
    let proxy: ProxyView?
}

struct PhoneProxyEditorSheet: View {
    @Environment(\.dismiss) private var dismiss
    let existing: ProxyView?
    var onSaved: ((ProxyView) -> Void)?

    @State private var quickLine = ""
    @State private var name = ""
    @State private var kind: ProxyKind = .http
    @State private var host = ""
    @State private var port = ""
    @State private var username = ""
    @State private var password = ""
    @State private var expectedCountry = ""
    @State private var testing = false
    @State private var result: Result<PhoneBrowserEngine.Egress, Error>?
    @State private var quickError = false
    @State private var confirmDelete = false

    private var portValue: Int? { Int(port).flatMap { (1...65535).contains($0) ? $0 : nil } }
    private var trimmedHost: String { host.trimmingCharacters(in: .whitespaces) }
    private var valid: Bool { !trimmedHost.isEmpty && portValue != nil }
    private var draft: ProxyView {
        let n = name.trimmingCharacters(in: .whitespaces)
        return ProxyView(id: existing?.id ?? UUID().uuidString, name: n.isEmpty ? "\(trimmedHost):\(port)" : n, kind: kind,
                         host: trimmedHost, port: portValue ?? 0,
                         socksRemoteDns: kind == .socks5,
                         expectedCountry: expectedCountry.trimmingCharacters(in: .whitespaces).uppercased().nilIfEmpty,
                         hasCredentials: !username.isEmpty)
    }
    private var problem: String? { valid ? PhoneBrowserEngine.phoneProblem(for: draft) : nil }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack(spacing: 8) {
                        TextField("host:port:user:pass", text: $quickLine)
                            .font(Typo.mono)
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                            .keyboardType(.URL)
                            .onSubmit { fill(from: quickLine) }
                        Button {
                            if let s = UIPasteboard.general.string { quickLine = s; fill(from: s) }
                        } label: { Image(systemName: "doc.on.clipboard") }
                            .buttonStyle(.borderless)
                            .accessibilityLabel("Paste proxy")
                    }
                } header: { Text("Quick fill") } footer: {
                    Text(quickError ? "That line wasn't recognised. Try host:port:user:pass or user:pass@host:port."
                                    : "Paste the line your provider gives you and the fields below fill in.")
                        .foregroundStyle(quickError ? Palette.failed : Palette.textTertiary)
                }

                Section("Proxy") {
                    TextField("Name (optional)", text: $name)
                    Picker("Type", selection: $kind) {
                        Text(ProxyKind.http.label).tag(ProxyKind.http)
                        Text(ProxyKind.socks5.label).tag(ProxyKind.socks5)
                    }
                    TextField("Host", text: $host)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                        .font(Typo.mono)
                    TextField("Port", text: $port).keyboardType(.numberPad).font(Typo.mono)
                }

                Section {
                    TextField("Username", text: $username)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .textContentType(.username)
                    SecureField("Password", text: $password).textContentType(.password)
                } header: { Text("Sign-in") } footer: {
                    Text(kind == .socks5 && !username.isEmpty
                         ? "Saved in this iPhone's Keychain. Note: iOS support for SOCKS5 with a password can be unreliable; use HTTP if your provider offers it."
                         : "Saved in this iPhone's Keychain only. Leave empty if the proxy allows your IP without a password.")
                }

                Section {
                    TextField("Expected country (e.g. DE)", text: $expectedCountry)
                        .textInputAutocapitalization(.characters).autocorrectionDisabled()
                } footer: { Text("The test warns you when the exit IP is somewhere else.") }

                Section {
                    Button { test() } label: {
                        HStack {
                            Label("Test from this iPhone", systemImage: "bolt.horizontal")
                            Spacer()
                            if testing { ProgressView() }
                        }
                    }
                    .disabled(!valid || testing || problem != nil)
                    if let problem {
                        Label(problem, systemImage: "exclamationmark.triangle.fill").font(Typo.small).foregroundStyle(Palette.starting)
                    }
                    if let result { resultRow(result) }
                }

                if existing != nil {
                    Section {
                        Button("Delete proxy", role: .destructive) { confirmDelete = true }
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle(existing == nil ? "New iPhone proxy" : "Edit iPhone proxy")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { save() }.fontWeight(.semibold).disabled(!valid)
                }
            }
            .confirmationDialog("Delete \(existing?.name ?? "proxy")?", isPresented: $confirmDelete, titleVisibility: .visible) {
                Button("Delete", role: .destructive) {
                    if let existing { PhoneProxyStore.shared.delete(existing.id) }
                    dismiss()
                }
            } message: {
                Text("Profiles that used it will ask for a route next time they open on this iPhone.")
            }
            .onAppear(perform: load)
            .onChange(of: kind) { result = nil }
            .onChange(of: host) { result = nil }
            .onChange(of: port) { result = nil }
        }
        .tint(Palette.accent)
    }

    @ViewBuilder
    private func resultRow(_ r: Result<PhoneBrowserEngine.Egress, Error>) -> some View {
        switch r {
        case .success(let e):
            VStack(alignment: .leading, spacing: 8) {
                Label("Working", systemImage: "checkmark.circle.fill").font(Typo.small.weight(.semibold)).foregroundStyle(Palette.live)
                FactRow(label: "Exit IP", value: e.ip)
                if let c = e.country { FactRow(label: "Country", value: c) }
                if let exp = expectedCountry.trimmingCharacters(in: .whitespaces).uppercased().nilIfEmpty, let c = e.country,
                   exp != c.uppercased() {
                    Label("Expected \(exp), got \(c)", systemImage: "exclamationmark.triangle.fill")
                        .font(Typo.small).foregroundStyle(Palette.starting)
                }
            }
            .padding(.vertical, 4)
        case .failure(let err):
            VStack(alignment: .leading, spacing: 4) {
                Label("Couldn't connect", systemImage: "xmark.circle.fill").font(Typo.small.weight(.semibold)).foregroundStyle(Palette.failed)
                Text(err.localizedDescription).font(Typo.caption).foregroundStyle(Palette.textSecondary)
            }
            .padding(.vertical, 4)
        }
    }

    private func fill(from line: String) {
        guard let p = ParsedProxy.parse(line) else { withAnimation { quickError = true }; return }
        quickError = false
        if let k = p.kind { kind = k }
        host = p.host
        port = String(p.port)
        username = p.username ?? ""
        password = p.password ?? ""
        quickLine = ""
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
    }

    private func load() {
        guard let p = existing else { return }
        name = p.name; kind = p.kind; host = p.host; port = String(p.port)
        expectedCountry = p.expectedCountry ?? ""
        if let c = PhoneProxyStore.shared.credential(for: p.id) { username = c.username; password = c.password }
    }

    private func test() {
        let cred = username.isEmpty ? nil : ProxyCredential(username: username, password: password)
        let draftSnapshot = draft
        guard let config = PhoneBrowserEngine.configuration(for: draftSnapshot, credential: cred) else { return }
        testing = true
        result = nil
        Task {
            do {
                let e = try await PhoneBrowserEngine.checkEgress(proxy: config)
                withAnimation(.snappy) { result = .success(e) }
                UINotificationFeedbackGenerator().notificationOccurred(.success)
            } catch {
                let probeReport = await OnDeviceProxyProber.probe(proxy: draftSnapshot, credential: cred)
                if let egress = probeReport.egress, probeReport.tunnelOk {
                    withAnimation(.snappy) { result = .success(.init(ip: egress.ip, country: egress.country)) }
                    UINotificationFeedbackGenerator().notificationOccurred(.success)
                } else {
                    withAnimation(.snappy) { result = .failure(error) }
                    UINotificationFeedbackGenerator().notificationOccurred(.error)
                }
            }
            testing = false
        }
    }

    private func save() {
        let p = draft
        PhoneProxyStore.shared.save(p, credential: ProxyCredential(username: username, password: password))
        UINotificationFeedbackGenerator().notificationOccurred(.success)
        onSaved?(PhoneProxyStore.shared.proxy(p.id) ?? p)
        dismiss()
    }
}

// MARK: - List shown in the Library

struct PhoneProxiesSection: View {
    let edit: (PhoneProxyEditTarget) -> Void
    private var store: PhoneProxyStore { PhoneProxyStore.shared }
    @State private var results: [String: Result<PhoneBrowserEngine.Egress, Error>] = [:]
    @State private var testing: Set<String> = []

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "On this iPhone", trailing: "\(store.proxies.count)")
            if store.proxies.isEmpty {
                Button { edit(PhoneProxyEditTarget(proxy: nil)) } label: {
                    HStack(spacing: 12) {
                        Image(systemName: "iphone.gen3.radiowaves.left.and.right")
                            .font(.title3)
                            .foregroundStyle(Palette.accent)
                            .frame(width: 38, height: 38)
                            .background(Palette.accent.opacity(0.13), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                        VStack(alignment: .leading, spacing: 3) {
                            Text("Add your own proxy").font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text)
                            Text("For the iPhone browser. Paste host:port:user:pass from any provider.")
                                .font(Typo.caption).foregroundStyle(Palette.textTertiary)
                                .multilineTextAlignment(.leading)
                        }
                        Spacer(minLength: 0)
                        Image(systemName: "plus.circle.fill").font(.title3).foregroundStyle(Palette.accent)
                    }
                    .card(padding: 14)
                }
                .buttonStyle(.plain)
            }
            ForEach(store.proxies) { p in
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 12) {
                        Image(systemName: "iphone")
                            .font(.body.weight(.semibold))
                            .foregroundStyle(Palette.live)
                            .frame(width: 38, height: 38)
                            .background(Palette.live.opacity(0.13), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                        VStack(alignment: .leading, spacing: 3) {
                            Text(p.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
                            Text("\(p.host):\(String(p.port))").font(Typo.monoSmall).foregroundStyle(Palette.textTertiary).lineLimit(1)
                        }
                        Spacer()
                        PillBadge(text: p.kind.label.uppercased())
                    }
                    HStack(spacing: 6) {
                        PillBadge(text: "IPHONE", tint: Palette.live)
                        if p.hasCredentials { PillBadge(text: "AUTH", tint: Palette.textSecondary) }
                        if let c = p.expectedCountry { PillBadge(text: c, tint: Palette.textSecondary) }
                        Spacer()
                        Button { test(p) } label: {
                            if testing.contains(p.id) { ProgressView().controlSize(.small) }
                            else { Label("Test", systemImage: "bolt.horizontal") }
                        }
                        .buttonStyle(SlabButtonStyle(tint: Palette.accent, compact: true))
                        .disabled(testing.contains(p.id))
                    }
                    if let r = results[p.id] {
                        Group {
                            switch r {
                            case .success(let e):
                                Label("Exit \(e.ip)" + (e.country.map { " · \($0)" } ?? ""), systemImage: "checkmark.circle.fill")
                                    .foregroundStyle(Palette.live)
                            case .failure(let err):
                                Label(err.localizedDescription, systemImage: "xmark.circle.fill").foregroundStyle(Palette.failed)
                            }
                        }
                        .font(Typo.monoSmall)
                        .transition(.opacity)
                    }
                }
                .card(padding: 14)
                .contentShape(Rectangle())
                .onTapGesture { edit(PhoneProxyEditTarget(proxy: p)) }
                .contextMenu {
                    Button { edit(PhoneProxyEditTarget(proxy: p)) } label: { Label("Edit", systemImage: "pencil") }
                    Button { test(p) } label: { Label("Test", systemImage: "bolt.horizontal") }
                    Button { UIPasteboard.general.string = "\(p.host):\(p.port)" } label: { Label("Copy host:port", systemImage: "doc.on.doc") }
                    Button(role: .destructive) { store.delete(p.id) } label: { Label("Delete", systemImage: "trash") }
                }
            }
        }
    }

    private func test(_ p: ProxyView) {
        guard let config = PhoneBrowserEngine.configuration(for: p, credential: store.credential(for: p.id)) else { return }
        testing.insert(p.id)
        Task {
            do {
                let e = try await PhoneBrowserEngine.checkEgress(proxy: config)
                withAnimation(.snappy) { results[p.id] = .success(e) }
                UINotificationFeedbackGenerator().notificationOccurred(.success)
            } catch {
                withAnimation(.snappy) { results[p.id] = .failure(error) }
                UINotificationFeedbackGenerator().notificationOccurred(.error)
            }
            testing.remove(p.id)
        }
    }
}
