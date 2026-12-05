import SwiftUI
import WebKit
import Network

// MARK: - Entry point: picks the connection, then opens the browser

/// Presented full screen for a profile. Works out how the profile connects
/// (its server proxy, a proxy defined on this iPhone, or direct), asking for
/// a sign-in once if needed, before opening the on-phone browser.
struct PhoneBrowserGate: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let profile: Profile

    @State private var ready: Ready?
    @State private var problem: String?
    @State private var needsCredential: ProxyView?
    @State private var choosing = false
    @State private var username = ""
    @State private var password = ""
    @State private var editingPhoneProxy: PhoneProxyEditTarget?
    @State private var showScanner = false

    private var phoneProxies: PhoneProxyStore { PhoneProxyStore.shared }

    struct Ready {
        let key: String
        let proxy: ProxyConfiguration?
        let proxyView: ProxyView?
        let note: String?
    }

    var body: some View {
        Group {
            if choosing {
                routeChooser
            } else if let ready {
                PhoneBrowserView(profile: profile, proxy: ready.proxy, proxyView: ready.proxyView, note: ready.note,
                                 onChangeRoute: { withAnimation(.snappy) { choosing = true } })
                    .id(ready.key)
            } else if let p = needsCredential {
                credentialForm(p)
            } else if let problem {
                blocked(problem)
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity).background(Palette.deep)
            }
        }
        .onAppear { if ready == nil && !choosing { resolve() } }
        .sheet(item: $editingPhoneProxy) { target in
            PhoneProxyEditorSheet(existing: target.proxy) { saved in pick(.phone(saved.id)) }
        }
        .sheet(isPresented: $showScanner, onDismiss: {
            // A scan may have supplied this profile's server-proxy login: retry with it.
            if let p = needsCredential, ProxyCredentialStore.read(proxyId: p.id, scope: store.phoneScope) != nil {
                pick(.server)
            } else if choosing, let saved = PhoneRoute.saved(scope: store.phoneScope, profileId: profile.id), isAvailable(saved) {
                pick(saved)
            }
        }) { PairingScannerSheet() }
    }

    // MARK: Resolving

    private func resolve() {
        let saved = PhoneRoute.saved(scope: store.phoneScope, profileId: profile.id)
        if let saved, isAvailable(saved) { open(saved); return }
        if store.proxy(profile.proxyId) != nil { open(.server); return }
        if !phoneProxies.proxies.isEmpty || profile.proxyRequired { choosing = true; return }
        open(.direct)
    }

    private func isAvailable(_ route: PhoneRoute) -> Bool {
        switch route {
        case .server: store.proxy(profile.proxyId) != nil
        case .phone(let id): phoneProxies.proxy(id) != nil
        case .direct: !profile.proxyRequired
        }
    }

    private func pick(_ route: PhoneRoute) {
        PhoneRoute.save(route, scope: store.phoneScope, profileId: profile.id)
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        ready = nil
        problem = nil
        needsCredential = nil
        choosing = false
        open(route)
    }

    private func open(_ route: PhoneRoute) {
        switch route {
        case .direct:
            if profile.proxyRequired { choosing = true; return }
            ready = Ready(key: route.raw, proxy: nil, proxyView: nil, note: nil)

        case .phone(let id):
            guard let pv = phoneProxies.proxy(id) else { choosing = true; return }
            if let issue = PhoneBrowserEngine.phoneProblem(for: pv) { problem = issue; return }
            let cred = pv.hasCredentials ? phoneProxies.credential(for: id) : nil
            guard let config = PhoneBrowserEngine.configuration(for: pv, credential: cred) else {
                problem = "\(pv.name) has an invalid port."
                return
            }
            ready = Ready(key: route.raw, proxy: config, proxyView: pv, note: nil)

        case .server:
            guard let pv = store.proxy(profile.proxyId) else { choosing = true; return }
            if store.isSample {
                ready = Ready(key: route.raw, proxy: nil, proxyView: nil,
                              note: "Sample proxies aren't real, so this browses directly. Add your own proxy with Change connection.")
                return
            }
            if let issue = PhoneBrowserEngine.phoneProblem(for: pv) {
                if profile.proxyRequired { problem = issue + " This profile requires a proxy, so pick one defined on this iPhone." }
                else { ready = Ready(key: route.raw, proxy: nil, proxyView: nil, note: issue + " Browsing directly.") }
                return
            }
            var cred: ProxyCredential?
            if pv.hasCredentials {
                cred = ProxyCredentialStore.read(proxyId: pv.id, scope: store.phoneScope)
                if cred == nil { needsCredential = pv; return }
            }
            guard let config = PhoneBrowserEngine.configuration(for: pv, credential: cred) else {
                problem = "\(pv.name) has an invalid port."
                return
            }
            ready = Ready(key: route.raw, proxy: config, proxyView: pv, note: nil)
        }
    }

    private var currentRoute: PhoneRoute? { ready.flatMap { PhoneRoute(raw: $0.key) } }

    // MARK: Route chooser

    private var routeChooser: some View {
        NavigationStack {
            List {
                Section {
                    HStack(spacing: 14) {
                        ProfileLamp(name: profile.name, color: profile.color, size: 46)
                        VStack(alignment: .leading, spacing: 3) {
                            Text("How should \(profile.name) connect?").font(Typo.headline).foregroundStyle(Palette.text)
                            Text("Remembered for this profile on this iPhone.").font(Typo.caption).foregroundStyle(Palette.textTertiary)
                        }
                    }
                    .listRowBackground(Color.clear)
                }

                if let pv = store.proxy(profile.proxyId) {
                    Section("Profile's server proxy") {
                        routeRow(.server, icon: "server.rack", title: pv.name,
                                 detail: "\(pv.kind.label) · \(pv.host):\(String(pv.port))",
                                 warning: store.isSample ? "Sample proxy, browses directly" : PhoneBrowserEngine.phoneProblem(for: pv))
                    }
                }

                Section {
                    ForEach(phoneProxies.proxies) { p in
                        routeRow(.phone(p.id), icon: "iphone", title: p.name,
                                 detail: "\(p.kind.label) · \(p.host):\(String(p.port))" + (p.hasCredentials ? " · auth" : ""),
                                 warning: nil)
                            .swipeActions {
                                Button { editingPhoneProxy = PhoneProxyEditTarget(proxy: p) } label: { Label("Edit", systemImage: "pencil") }
                                    .tint(Palette.accent)
                            }
                    }
                    Button { editingPhoneProxy = PhoneProxyEditTarget(proxy: nil) } label: {
                        Label("Add a proxy", systemImage: "plus.circle.fill").font(Typo.body.weight(.medium))
                    }
                    Button { showScanner = true } label: {
                        Label("Scan pairing code from your Mac", systemImage: "qrcode.viewfinder").font(Typo.body.weight(.medium))
                    }
                } header: { Text("Your proxies on this iPhone") } footer: {
                    Text("Paste host:port:user:pass from any provider. Saved only on this iPhone, with the password in the Keychain.")
                }

                Section {
                    routeRow(.direct, icon: "wifi", title: "Direct",
                             detail: profile.proxyRequired ? "Not allowed: this profile requires a proxy" : "Your iPhone's own connection and IP",
                             warning: nil, disabled: profile.proxyRequired)
                }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle("Connection")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(ready == nil ? "Close" : "Cancel") {
                        if ready == nil { dismiss() } else { withAnimation(.snappy) { choosing = false } }
                    }
                }
            }
        }
        .tint(Palette.accent)
    }

    private func routeRow(_ route: PhoneRoute, icon: String, title: String, detail: String,
                          warning: String?, disabled: Bool = false) -> some View {
        Button { pick(route) } label: {
            HStack(spacing: 12) {
                Image(systemName: icon)
                    .font(.body.weight(.semibold))
                    .foregroundStyle(Palette.accent)
                    .frame(width: 34, height: 34)
                    .background(Palette.accent.opacity(0.13), in: RoundedRectangle(cornerRadius: Radius.medium, style: .continuous))
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
                    Text(detail).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary).lineLimit(2)
                    if let warning {
                        Text(warning).font(Typo.caption).foregroundStyle(Palette.starting).lineLimit(2)
                    }
                }
                Spacer(minLength: 0)
                if currentRoute == route {
                    Image(systemName: "checkmark").font(.body.weight(.bold)).foregroundStyle(Palette.accent)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(disabled)
        .opacity(disabled ? 0.45 : 1)
    }

    // MARK: Sign-in for a server proxy

    private func credentialForm(_ p: ProxyView) -> some View {
        NavigationStack {
            Form {
                Section {
                    VStack(alignment: .leading, spacing: 8) {
                        Image(systemName: "key.horizontal.fill").font(.title2).foregroundStyle(Palette.accent)
                        Text("Sign in to \(p.name)").font(Typo.headline)
                        Text("Your server keeps this proxy's password private and never sends it to the phone. Enter it once here; it's saved in this iPhone's Keychain.")
                            .font(Typo.small).foregroundStyle(Palette.textSecondary)
                    }
                    .padding(.vertical, 6)
                }
                Section("\(p.kind.label) · \(p.host):\(String(p.port))") {
                    TextField("Username", text: $username)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .textContentType(.username)
                    SecureField("Password", text: $password).textContentType(.password)
                }
                Section {
                    Button { showScanner = true } label: { Label("Scan pairing code from your Mac", systemImage: "qrcode.viewfinder") }
                    Button("Use another connection") { needsCredential = nil; choosing = true }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle(profile.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Continue") {
                        let c = ProxyCredential(username: username, password: password)
                        ProxyCredentialStore.write(c, proxyId: p.id, scope: store.phoneScope)
                        needsCredential = nil
                        open(.server)
                    }
                    .fontWeight(.semibold)
                    .disabled(username.isEmpty)
                }
            }
        }
        .tint(Palette.accent)
    }

    private func blocked(_ message: String) -> some View {
        VStack(spacing: 18) {
            Spacer()
            ProfileLamp(name: profile.name, color: profile.color, size: 64)
            Text("Can't open on iPhone").font(Typo.title).foregroundStyle(Palette.text)
            Text(message).font(Typo.body).multilineTextAlignment(.center).foregroundStyle(Palette.textSecondary)
                .padding(.horizontal, 32)
            Button("Choose another connection") { problem = nil; choosing = true }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
            Button("Close") { dismiss() }
                .buttonStyle(SlabButtonStyle(tint: Palette.textSecondary))
            Spacer()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(HollowBackdrop())
    }
}

// MARK: - Browser state

@Observable
final class PhoneBrowserModel: NSObject, WKNavigationDelegate, WKUIDelegate, WKDownloadDelegate {
    let webView: WKWebView
    let identity: PhoneBrowserEngine.Identity
    var title = ""
    var url: URL?
    var progress: Double = 0
    var isLoading = false
    var canGoBack = false
    var canGoForward = false
    var loadError: String?
    var desktopMode: Bool

    @ObservationIgnored private var observers: [NSKeyValueObservation] = []

    init(profile: Profile, scope: String, identity: PhoneBrowserEngine.Identity, proxy: ProxyConfiguration?) {
        self.identity = identity
        self.desktopMode = identity.desktop
        let config = WKWebViewConfiguration()
        let dataStore = PhoneBrowserEngine.dataStore(profileId: profile.id, scope: scope)
        dataStore.proxyConfigurations = proxy.map { [$0] } ?? []
        config.websiteDataStore = dataStore
        config.allowsInlineMediaPlayback = true
        config.defaultWebpagePreferences.preferredContentMode = identity.desktop ? .desktop : .mobile
        let script = WKUserScript(source: PhoneBrowserEngine.identityScript(identity),
                                  injectionTime: .atDocumentStart, forMainFrameOnly: false)
        config.userContentController.addUserScript(script)
        webView = WKWebView(frame: .zero, configuration: config)
        webView.customUserAgent = identity.userAgent
        webView.allowsBackForwardNavigationGestures = true
        webView.isOpaque = false
        webView.backgroundColor = .clear
        super.init()
        webView.navigationDelegate = self
        webView.uiDelegate = self
        observe()
    }

    private func observe() {
        func on<V>(_ kp: KeyPath<WKWebView, V>, _ apply: @escaping (PhoneBrowserModel, WKWebView) -> Void) {
            observers.append(webView.observe(kp, options: [.initial, .new]) { [weak self] wv, _ in
                MainActor.assumeIsolated { if let self { apply(self, wv) } }
            })
        }
        on(\.estimatedProgress) { m, w in m.progress = w.estimatedProgress }
        on(\.isLoading) { m, w in m.isLoading = w.isLoading }
        on(\.title) { m, w in m.title = w.title ?? "" }
        on(\.url) { m, w in m.url = w.url }
        on(\.canGoBack) { m, w in m.canGoBack = w.canGoBack }
        on(\.canGoForward) { m, w in m.canGoForward = w.canGoForward }
    }

    func load(_ url: URL) {
        loadError = nil
        var request = URLRequest(url: url)
        if let lang = identity.acceptLanguage { request.setValue(lang, forHTTPHeaderField: "Accept-Language") }
        webView.load(request)
    }

    /// Address bar input: a URL, a bare domain, or a search.
    func go(_ raw: String) {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        if let u = URL(string: text), let scheme = u.scheme, ["http", "https"].contains(scheme.lowercased()) {
            load(u)
        } else if !text.contains(" "), text.contains("."), let u = URL(string: "https://\(text)") {
            load(u)
        } else {
            var c = URLComponents(string: "https://duckduckgo.com/")!
            c.queryItems = [URLQueryItem(name: "q", value: text)]
            if let u = c.url { load(u) }
        }
    }

    func toggleDesktop() {
        desktopMode.toggle()
        if let current = webView.url {
            let prefs = WKWebpagePreferences()
            prefs.preferredContentMode = desktopMode ? .desktop : .mobile
            webView.configuration.defaultWebpagePreferences = prefs
            load(current)
        }
    }

    // Navigation delegate

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        loadError = nil
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        fail(error)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        fail(error)
    }

    private func fail(_ error: Error) {
        let ns = error as NSError
        if ns.domain == NSURLErrorDomain && ns.code == NSURLErrorCancelled { return }
        if ns.domain == "WebKitErrorDomain" && ns.code == 102 { return } // frame load interrupted
        loadError = ns.localizedDescription
    }

    /// Links that open a new window load in this one, so they stay in the profile.
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                 for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if navigationAction.targetFrame == nil, let u = navigationAction.request.url { load(u) }
        return nil
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                 preferences: WKWebpagePreferences) async -> (WKNavigationActionPolicy, WKWebpagePreferences) {
        preferences.preferredContentMode = desktopMode ? .desktop : .mobile
        if navigationAction.shouldPerformDownload { return (.download, preferences) }
        if let scheme = navigationAction.request.url?.scheme?.lowercased(),
           !["http", "https", "about", "data", "blob", "javascript"].contains(scheme) {
            return (.cancel, preferences)
        }
        return (.allow, preferences)
    }

    /// Responses the phone can't display (zip, pdf handlers, …) become downloads.
    func webView(_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse) async -> WKNavigationResponsePolicy {
        navigationResponse.canShowMIMEType ? .allow : .download
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        download.delegate = self
    }

    func webView(_ webView: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) {
        download.delegate = self
    }

    // MARK: Downloads

    @ObservationIgnored private var pendingDestination: URL?

    nonisolated static func downloadsDirectory() -> URL {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent("Downloads", isDirectory: true)
        try? FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        return base
    }

    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse,
                  suggestedFilename: String) async -> URL? {
        let dir = Self.downloadsDirectory()
        let clean = (suggestedFilename.isEmpty ? "download" : suggestedFilename).replacingOccurrences(of: "/", with: "-")
        var url = dir.appendingPathComponent(clean)
        var n = 1
        while FileManager.default.fileExists(atPath: url.path) {
            let base = (clean as NSString).deletingPathExtension
            let ext = (clean as NSString).pathExtension
            url = dir.appendingPathComponent(ext.isEmpty ? "\(base)-\(n)" : "\(base)-\(n).\(ext)")
            n += 1
        }
        pendingDestination = url
        return url
    }

    func downloadDidFinish(_ download: WKDownload) {
        let url = pendingDestination
        pendingDestination = nil
        guard let url else { return }
        NotificationCenter.default.post(name: PhoneBrowserView.downloadFinished, object: nil, userInfo: ["url": url])
    }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
        pendingDestination = nil
        NotificationCenter.default.post(name: PhoneBrowserView.downloadFinished, object: nil,
                                        userInfo: ["message": "Download failed: \(error.localizedDescription)"])
    }
}

struct WebViewHost: UIViewRepresentable {
    let webView: WKWebView
    func makeUIView(context: Context) -> WKWebView { webView }
    func updateUIView(_ uiView: WKWebView, context: Context) {}
}

// MARK: - Browser screen

struct PhoneBrowserView: View {
    static let downloadFinished = Notification.Name("hollow.downloadFinished")

    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let profile: Profile
    let proxyView: ProxyView?
    let note: String?
    var onChangeRoute: () -> Void = {}
    private let proxy: ProxyConfiguration?

    @State private var tabs: [PhoneBrowserModel]
    @State private var activeTabIndex = 0
    @State private var address = ""
    @State private var editing = false
    @State private var egress: EgressState = .checking
    @State private var showInfo = false
    @State private var confirmClear = false
    @State private var noteVisible = true
    @State private var editingIdentity = false
    @State private var shareItem: DownloadShare?
    @State private var downloadNotice: String?
    @FocusState private var addressFocused: Bool

    private var modelIndex: Int { max(0, min(activeTabIndex, tabs.count - 1)) }
    private var model: PhoneBrowserModel { tabs[modelIndex] }
    private var hasIdentityOverride: Bool {
        PhoneIdentityOverride.load(scope: store.phoneScope, profileId: profile.id) != nil
    }

    enum EgressState: Equatable {
        case checking
        case ok(PhoneBrowserEngine.Egress)
        case failed(String)
    }

    init(profile: Profile, proxy: ProxyConfiguration?, proxyView: ProxyView?, note: String?, onChangeRoute: @escaping () -> Void = {}) {
        self.onChangeRoute = onChangeRoute
        self.profile = profile
        self.proxy = proxy
        self.proxyView = proxyView
        self.note = note
        // The store isn't reachable in init, so the scope is read from the same defaults the store writes.
        let mode = UserDefaults.standard.string(forKey: "hollow.mode")
        let scope = mode == "sample" ? "sample" : (UserDefaults.standard.string(forKey: "hollow.server.url") ?? "")
        let override = PhoneIdentityOverride.load(scope: scope, profileId: profile.id)
        let identity = PhoneBrowserEngine.identity(for: profile, geo: nil, override: override)
        _tabs = State(initialValue: [PhoneBrowserModel(profile: profile, scope: scope, identity: identity, proxy: proxy)])
    }

    private var tint: Color { Color(hexString: profile.color) }

    var body: some View {
        VStack(spacing: 0) {
            topBar
            tabStrip
            ZStack(alignment: .top) {
                Palette.deep
                ForEach(Array(tabs.enumerated()), id: \.offset) { index, tab in
                    WebViewHost(webView: tab.webView)
                        .id(ObjectIdentifier(tab))
                        .opacity(index == modelIndex ? 1 : 0)
                        .allowsHitTesting(index == modelIndex)
                        .ignoresSafeArea(.container, edges: .bottom)
                }
                if let err = model.loadError { errorCard(err) }
                if let note, noteVisible {
                    noteCard(note).padding(12).transition(.move(edge: .top).combined(with: .opacity))
                }
            }
            bottomBar
        }
        .background(Palette.surface.ignoresSafeArea())
        .task { await start() }
        .sheet(isPresented: $showInfo) { infoSheet }
        .sheet(isPresented: $editingIdentity, onDismiss: { applyIdentityOverride() }) {
            PhoneIdentityOverrideSheet(scope: store.phoneScope, profileId: profile.id)
        }
        .sheet(item: $shareItem) { item in
            ActivityView(items: [item.url])
        }
        .overlay(alignment: .top) { downloadToast }
        .confirmationDialog("Clear \(profile.name)'s phone data?", isPresented: $confirmClear, titleVisibility: .visible) {
            Button("Clear cookies and site data", role: .destructive) { clearData() }
        } message: {
            Text("Removes every cookie, login and stored item this profile has on this iPhone. Your server's copy isn't touched.")
        }
        .onReceive(NotificationCenter.default.publisher(for: Self.downloadFinished)) { notification in
            if let url = notification.userInfo?["url"] as? URL {
                withAnimation(.snappy) { shareItem = DownloadShare(url: url) }
            } else if let message = notification.userInfo?["message"] as? String {
                withAnimation(.snappy) { downloadNotice = message }
                Task {
                    try? await Task.sleep(for: .seconds(4))
                    if downloadNotice == message { withAnimation(.snappy) { downloadNotice = nil } }
                }
            }
        }
        .sensoryFeedback(.impact(weight: .light), trigger: model.isLoading) { old, new in old && !new }
    }

    private func start() async {
        // Apply the identity once it's known (identity lookups need the store).
        let identity = currentIdentity()
        if differs(identity, model.identity) {
            withAnimation(.snappy) { tabs[modelIndex] = PhoneBrowserModel(profile: profile, scope: store.phoneScope, identity: identity, proxy: proxy) }
        }
        model.load(identity.homepage)
        if note != nil {
            try? await Task.sleep(for: .seconds(6))
            withAnimation(.snappy) { noteVisible = false }
        }
    }

    private func currentIdentity() -> PhoneBrowserEngine.Identity {
        PhoneBrowserEngine.identity(for: profile, geo: store.identity(profile.identityId),
                                    override: PhoneIdentityOverride.load(scope: store.phoneScope, profileId: profile.id))
    }

    private func differs(_ a: PhoneBrowserEngine.Identity, _ b: PhoneBrowserEngine.Identity) -> Bool {
        a.userAgent != b.userAgent || a.desktop != b.desktop || a.languages != b.languages
            || a.timezone != b.timezone || a.latitude != b.latitude || a.longitude != b.longitude || a.homepage != b.homepage
    }

    /// Re-applies the per-profile identity override after it was edited.
    private func applyIdentityOverride() {
        let identity = currentIdentity()
        guard differs(identity, model.identity) else { return }
        let replacement = PhoneBrowserModel(profile: profile, scope: store.phoneScope, identity: identity, proxy: proxy)
        withAnimation(.snappy) { tabs[modelIndex] = replacement }
        replacement.load(identity.homepage)
    }

    private func refreshEgress() async {
        egress = .checking
        do {
            let e = try await PhoneBrowserEngine.checkEgress(proxy: proxy)
            EgressHistory.record(e, proxyName: proxyView?.name ?? "Direct", scope: store.phoneScope, profileId: profile.id)
            withAnimation(.snappy) { egress = .ok(e) }
        } catch {
            withAnimation(.snappy) { egress = .failed(proxy == nil ? "No connection" : "Proxy unreachable") }
        }
    }

    // MARK: Bars

    private var topBar: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Button { dismiss() } label: {
                    Image(systemName: "xmark")
                        .font(.footnote.weight(.bold))
                        .frame(width: 34, height: 34)
                        .background(Circle().fill(Palette.elevated))
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .foregroundStyle(Palette.text)
                .accessibilityLabel("Close browser")

                addressField

                Button { showInfo = true } label: {
                    ProfileLamp(name: profile.name, color: profile.color, live: true, size: 32)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("\(profile.name) profile details")
            }
            .padding(.horizontal, 12)
            .padding(.top, 6)
            .padding(.bottom, 8)

            GeometryReader { geo in
                Rectangle()
                    .fill(LinearGradient(colors: [tint, Palette.accent], startPoint: .leading, endPoint: .trailing))
                    .frame(width: geo.size.width * model.progress)
                    .opacity(model.isLoading ? 1 : 0)
                    .animation(.easeOut(duration: 0.25), value: model.progress)
                    .animation(.easeOut(duration: 0.4), value: model.isLoading)
            }
            .frame(height: 2)
        }
        .background(Palette.surface)
    }

    // MARK: Tabs

    private var tabStrip: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(Array(tabs.enumerated()), id: \.offset) { index, tab in
                    tabPill(index, tab)
                }
                Button { addTab() } label: {
                    Image(systemName: "plus")
                        .font(.footnote.weight(.bold))
                        .frame(width: 28, height: 28)
                        .background(Circle().fill(Palette.inset))
                        .overlay(Circle().strokeBorder(Palette.stroke))
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .foregroundStyle(Palette.text)
                .accessibilityLabel("New tab")
            }
            .padding(.horizontal, 12)
        }
        .padding(.vertical, 6)
        .background(Palette.surface)
        .overlay(alignment: .top) { Rectangle().fill(Palette.stroke).frame(height: 1) }
    }

    private func tabPill(_ index: Int, _ tab: PhoneBrowserModel) -> some View {
        let selected = index == modelIndex
        return HStack(spacing: 0) {
            Button { withAnimation(.snappy) { activeTabIndex = index } } label: {
                HStack(spacing: 6) {
                    StatusDot(color: selected ? tint : (tab.isLoading ? Palette.starting : Palette.textTertiary),
                              pulsing: tab.isLoading, size: 6)
                    Text(tab.title.nilIfEmpty ?? tab.url?.host() ?? "New tab")
                        .font(Typo.caption)
                        .foregroundStyle(Palette.text)
                        .lineLimit(1)
                        .frame(maxWidth: 104)
                }
                .padding(.leading, 10)
                .padding(.vertical, 6)
            }
            .buttonStyle(.plain)
            if tabs.count > 1 {
                Button { closeTab(index) } label: {
                    Image(systemName: "xmark")
                        .font(.caption2.weight(.bold))
                        .foregroundStyle(Palette.textTertiary)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Close tab")
            }
        }
        .background(Capsule().fill(selected ? Palette.elevated : Palette.inset))
        .overlay(Capsule().strokeBorder(selected ? tint.opacity(0.55) : Palette.stroke))
    }

    private func addTab() {
        let tab = PhoneBrowserModel(profile: profile, scope: store.phoneScope, identity: model.identity, proxy: proxy)
        withAnimation(.snappy) {
            tabs.append(tab)
            activeTabIndex = tabs.count - 1
        }
        tab.load(model.identity.homepage)
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
    }

    private func closeTab(_ index: Int) {
        guard tabs.count > 1 else { dismiss(); return }
        withAnimation(.snappy) {
            tabs.remove(at: index)
            if index < activeTabIndex {
                activeTabIndex -= 1
            } else if activeTabIndex >= tabs.count {
                activeTabIndex = tabs.count - 1
            }
        }
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
    }

    @ViewBuilder
    private var downloadToast: some View {
        if let notice = downloadNotice {
            HStack(spacing: 8) {
                Image(systemName: "arrow.down.circle.fill").foregroundStyle(Palette.starting)
                Text(notice).font(Typo.small).foregroundStyle(Palette.text).lineLimit(2)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(.ultraThinMaterial, in: Capsule())
            .padding(.top, 8)
            .transition(.move(edge: .top).combined(with: .opacity))
        }
    }

    private var addressField: some View {
        HStack(spacing: 7) {
            Image(systemName: model.url?.scheme == "https" ? "lock.fill" : "globe")
                .font(.caption.weight(.semibold))
                .foregroundStyle(Palette.textTertiary)
            if editing {
                TextField("Search or enter address", text: $address)
                    .font(Typo.small)
                    .keyboardType(.webSearch)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.go)
                    .focused($addressFocused)
                    .onSubmit {
                        model.go(address)
                        editing = false
                    }
                Button { address = "" } label: { Image(systemName: "xmark.circle.fill") }
                    .foregroundStyle(Palette.textTertiary)
                    .accessibilityLabel("Clear address")
            } else {
                Text(model.url?.host() ?? (model.title.isEmpty ? "Loading…" : model.title))
                    .font(Typo.small.weight(.medium))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity)
                if model.isLoading {
                    Button { model.webView.stopLoading() } label: { Image(systemName: "xmark") }
                        .font(.caption.weight(.bold))
                        .foregroundStyle(Palette.textSecondary)
                        .accessibilityLabel("Stop loading")
                } else {
                    Button { model.webView.reload() } label: { Image(systemName: "arrow.clockwise") }
                        .font(.caption.weight(.bold))
                        .foregroundStyle(Palette.textSecondary)
                        .accessibilityLabel("Reload")
                }
            }
        }
        .padding(.horizontal, 12)
        .frame(height: 38)
        .background(Capsule().fill(Palette.inset))
        .overlay(Capsule().strokeBorder(editing ? tint.opacity(0.6) : Palette.stroke))
        .contentShape(Capsule())
        .onTapGesture {
            guard !editing else { return }
            address = model.url?.absoluteString ?? ""
            editing = true
            addressFocused = true
        }
        .onChange(of: addressFocused) { _, f in if !f { editing = false } }
    }

    private var bottomBar: some View {
        VStack(spacing: 8) {
            egressPill
                .task { await refreshEgress() }
            HStack {
                barButton("chevron.backward", "Back", enabled: model.canGoBack) { model.webView.goBack() }
                barButton("chevron.forward", "Forward", enabled: model.canGoForward) { model.webView.goForward() }
                if let url = model.url {
                    ShareLink(item: url) {
                        Image(systemName: "square.and.arrow.up").font(.body.weight(.medium)).frame(maxWidth: .infinity, minHeight: 40)
                    }
                    .foregroundStyle(Palette.text)
                } else {
                    barButton("square.and.arrow.up", "Share", enabled: false) {}
                }
                barButton("house", "Home", enabled: true) { model.load(model.identity.homepage) }
                Menu {
                    Button { model.toggleDesktop() } label: {
                        Label(model.desktopMode ? "Request mobile site" : "Request desktop site",
                              systemImage: model.desktopMode ? "iphone" : "desktopcomputer")
                    }
                    if let url = model.url {
                        Button { UIPasteboard.general.url = url } label: { Label("Copy link", systemImage: "link") }
                    }
                    Button { Task { await refreshEgress() } } label: { Label("Check exit IP again", systemImage: "network") }
                    Button { editingIdentity = true } label: {
                        Label(hasIdentityOverride ? "Edit iPhone identity" : "Customise identity on this iPhone", systemImage: "wand.and.stars")
                    }
                    Button { onChangeRoute() } label: { Label("Change connection", systemImage: "arrow.triangle.branch") }
                    Button { showInfo = true } label: { Label("What sites see", systemImage: "person.text.rectangle") }
                    Divider()
                    Button(role: .destructive) { confirmClear = true } label: {
                        Label("Clear this profile's phone data", systemImage: "trash")
                    }
                } label: {
                    Image(systemName: "ellipsis.circle").font(.body.weight(.medium)).frame(maxWidth: .infinity, minHeight: 40)
                }
                .foregroundStyle(Palette.text)
                .accessibilityLabel("More")
            }
        }
        .padding(.top, 8)
        .padding(.horizontal, 8)
        .background(Palette.surface.ignoresSafeArea(edges: .bottom))
        .overlay(alignment: .top) { Rectangle().fill(Palette.stroke).frame(height: 1) }
    }

    private func barButton(_ icon: String, _ label: String, enabled: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon).font(.body.weight(.medium)).frame(maxWidth: .infinity, minHeight: 40)
        }
        .foregroundStyle(Palette.text)
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.35)
        .accessibilityLabel(label)
    }

    private var egressPill: some View {
        let (color, text, pulse): (Color, String, Bool) = {
            let route = proxyView.map { $0.name } ?? "Direct"
            switch egress {
            case .checking: return (Palette.starting, "\(route) · checking exit…", true)
            case .ok(let e): return (proxyView == nil ? Palette.textSecondary : Palette.live,
                                     "\(route) · exit \(e.ip)" + (e.country.map { " · \($0)" } ?? ""), proxyView != nil)
            case .failed(let m): return (Palette.failed, "\(route) · \(m)", false)
            }
        }()
        return HStack(spacing: 2) {
            StatusDot(color: color, pulsing: pulse, size: 6).id(text)
            Text(text)
                .font(Typo.monoSmall)
                .foregroundStyle(Palette.textSecondary)
                .lineLimit(1)
                .contentTransition(.opacity)
        }
        .padding(.trailing, 10)
        .padding(.vertical, 1)
        .background(Capsule().fill(Palette.inset))
        .overlay(Capsule().strokeBorder(Palette.stroke))
        .onTapGesture { showInfo = true }
    }

    // MARK: Overlays

    private func noteCard(_ text: String) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "info.circle.fill").foregroundStyle(Palette.starting)
            Text(text).font(Typo.small).foregroundStyle(Palette.text)
            Spacer(minLength: 0)
            Button { withAnimation(.snappy) { noteVisible = false } } label: { Image(systemName: "xmark").font(.caption.weight(.bold)) }
                .foregroundStyle(Palette.textTertiary)
                .accessibilityLabel("Dismiss")
        }
        .padding(12)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.starting.opacity(0.4)))
    }

    private func errorCard(_ message: String) -> some View {
        VStack(spacing: 14) {
            Image(systemName: proxyView == nil ? "wifi.exclamationmark" : "network.slash")
                .font(.system(size: 34, weight: .light))
                .foregroundStyle(Palette.failed)
            Text("Couldn't load the page").font(Typo.headline).foregroundStyle(Palette.text)
            Text(message).font(Typo.small).multilineTextAlignment(.center).foregroundStyle(Palette.textSecondary)
            if let p = proxyView {
                Text("Traffic goes only through \(p.name). If it's down, nothing loads; that's on purpose, so this profile never leaks your real IP.")
                    .font(Typo.caption).multilineTextAlignment(.center).foregroundStyle(Palette.textTertiary)
            }
            Button { model.loadError = nil; model.webView.reload() } label: { Label("Try again", systemImage: "arrow.clockwise") }
                .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true, compact: true))
        }
        .padding(24)
        .frame(maxWidth: 420)
        .card()
        .padding(24)
        .frame(maxHeight: .infinity)
    }

    // MARK: Info sheet

    private var infoSheet: some View {
        let id = model.identity
        return NavigationStack {
            List {
                Section {
                    HStack(spacing: 14) {
                        ProfileLamp(name: profile.name, color: profile.color, live: true, size: 48)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(profile.name).font(Typo.headline)
                            Text("Browsing on this iPhone").font(Typo.caption).foregroundStyle(Palette.textTertiary)
                        }
                    }
                    .listRowBackground(Color.clear)
                }
                Section("Network") {
                    LabeledContent("Route", value: proxyView.map { "\($0.name) · \($0.kind.label)" } ?? "Direct")
                    Button { showInfo = false; onChangeRoute() } label: { Label("Change connection", systemImage: "arrow.triangle.branch") }
                    switch egress {
                    case .ok(let e):
                        LabeledContent("Exit IP") { Text(e.ip).font(Typo.mono) }
                        if let c = e.country { LabeledContent("Country", value: c) }
                        if let exp = proxyView?.expectedCountry, let c = e.country, !exp.isEmpty {
                            Label(exp.uppercased() == c.uppercased() ? "Matches the expected country" : "Expected \(exp.uppercased()), got \(c)",
                                  systemImage: exp.uppercased() == c.uppercased() ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                .foregroundStyle(exp.uppercased() == c.uppercased() ? Palette.live : Palette.starting)
                        }
                    case .checking: LabeledContent("Exit IP", value: "Checking…")
                    case .failed(let m): LabeledContent("Exit IP") { Text(m).foregroundStyle(Palette.failed) }
                    }
                }
                Section {
                    LabeledContent("User agent") {
                        Text(id.userAgent ?? "iPhone Safari (default)").font(Typo.monoSmall).lineLimit(3)
                    }
                    LabeledContent("Site version", value: model.desktopMode ? "Desktop" : "Mobile")
                    LabeledContent("Languages", value: id.languages.isEmpty ? "iPhone default" : id.languages.joined(separator: ", "))
                    LabeledContent("Time zone", value: id.timezone ?? "iPhone default")
                    if let lat = id.latitude, let lon = id.longitude {
                        LabeledContent("Location") { Text(String(format: "%.4f, %.4f", lat, lon)).font(Typo.mono) }
                    } else {
                        LabeledContent("Location", value: "Not shared")
                    }
                    if let p = id.platform { LabeledContent("Platform", value: p) }
                } header: { Text("What sites see") } footer: {
                    Text("Identity values are applied with page scripts. They cover what most sites check, but a determined site may still detect WebKit on iPhone. Canvas and audio noise from the desktop browser aren't applied here.")
                }
                Section("Recent exits") {
                    let history = EgressHistory.entries(scope: store.phoneScope, profileId: profile.id)
                    if history.isEmpty {
                        Text("No exit checks yet.").font(Typo.caption).foregroundStyle(Palette.textTertiary)
                    }
                    ForEach(history.prefix(6)) { entry in
                        HStack(spacing: 10) {
                            Text(entry.ip).font(Typo.monoSmall).foregroundStyle(Palette.text)
                            if let c = entry.country { Text(c).font(Typo.monoSmall).foregroundStyle(Palette.textTertiary) }
                            Spacer(minLength: 8)
                            Text(entry.proxyName).font(Typo.caption).foregroundStyle(Palette.textTertiary).lineLimit(1)
                            Text(entry.date, format: .dateTime.hour().minute())
                                .font(Typo.caption).foregroundStyle(Palette.textTertiary)
                        }
                    }
                    if !history.isEmpty {
                        Button("Clear history", role: .destructive) {
                            EgressHistory.clear(scope: store.phoneScope, profileId: profile.id)
                        }
                    }
                }
                Section {
                    LabeledContent("Cookies & storage", value: "Only this profile, on this iPhone")
                    Button { showInfo = false; editingIdentity = true } label: {
                        Label(hasIdentityOverride ? "Edit iPhone identity" : "Customise identity on this iPhone",
                              systemImage: "wand.and.stars")
                    }
                    Button("Clear this profile's phone data", role: .destructive) { showInfo = false; confirmClear = true }
                } footer: {
                    Text("Separate from Safari, from other profiles, and from the browser on your server.")
                }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle("Profile on iPhone")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { showInfo = false } } }
        }
        .presentationDetents([.medium, .large])
        .tint(Palette.accent)
    }

    private func clearData() {
        let types = WKWebsiteDataStore.allWebsiteDataTypes()
        Task {
            await model.webView.configuration.websiteDataStore.removeData(ofTypes: types, modifiedSince: .distantPast)
            UINotificationFeedbackGenerator().notificationOccurred(.success)
            model.load(model.identity.homepage)
        }
    }
}
