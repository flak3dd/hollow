//
//  IsolatedBrowserView.swift
//  HollowiOS
//
//  Tab 3 (Mode B): Native on-device isolated mobile browser powered by:
//   - iOS 17+ per-profile `WKWebsiteDataStore(forIdentifier: profile.id)`
//   - iOS 17+ native per-profile `Network.ProxyConfiguration` (HTTP/SOCKS5)
//   - Built-in WAF clearance cookie hygiene (`HollowWAFHygiene`)
//   - Isolated-world Mobile Co-Pilot (`WKContentWorld.defaultClient`) with
//     non-mutating `StageFills` previews and Face ID `@vault` + TOTP fill.
//

import HollowKit
import Network
import SwiftUI
import WebKit

struct StagedMobileField: Identifiable, Equatable {
    let id: String
    let label: String
    let fieldKind: String // "username" | "password" | "totp" | "other"
    let selector: String
}

@MainActor
@Observable
final class IsolatedBrowserController: NSObject, WKNavigationDelegate {
    var activeProfileId: UUID?
    var currentURLString: String = "https://hollowbrowser.com"
    var pageTitle: String = "Hollow Mobile"
    var isLoading: Bool = false
    var estimatedProgress: Double = 0
    var canGoBack: Bool = false
    var canGoForward: Bool = false
    var detectedFields: [StagedMobileField] = []
    var lastWafPurgeCount: Int?

    weak var webView: WKWebView?

    func configureDataStore(for profile: MobileProfile, proxyPassword: String?) -> WKWebsiteDataStore {
        let store = WKWebsiteDataStore(forIdentifier: profile.id)
        if let proxy = profile.proxy {
            let endpoint = NWEndpoint.hostPort(
                host: NWEndpoint.Host(proxy.host),
                port: NWEndpoint.Port(integerLiteral: UInt16(clamping: proxy.port))
            )
            var config: ProxyConfiguration
            switch proxy.kind {
            case .socks5:
                config = ProxyConfiguration(socksv5Proxy: endpoint)
            case .http, .wireGuard:
                config = ProxyConfiguration(httpCONNECTProxy: endpoint)
            }
            if let user = proxy.username, !user.isEmpty, let pass = proxyPassword, !pass.isEmpty {
                config.applyCredential(username: user, password: pass)
            }
            store.proxyConfigurations = [config]
        } else {
            store.proxyConfigurations = []
        }
        return store
    }

    func navigate(to raw: String) {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        let normalized = trimmed.contains("://") ? trimmed : "https://\(trimmed)"
        guard let url = URL(string: normalized) else { return }
        currentURLString = url.absoluteString
        webView?.load(URLRequest(url: url))
    }

    /// Inspects form fields inside `WKContentWorld.defaultClient` so host page
    /// scripts can never detect or intercept the Co-Pilot probe.
    func scanFormFieldsInIsolatedWorld() async {
        guard let webView else { return }
        let js = """
        (() => {
          const inputs = Array.from(document.querySelectorAll('input, textarea'));
          const out = [];
          inputs.forEach((el, idx) => {
            const type = (el.getAttribute('type') || 'text').toLowerCase();
            if (['hidden','submit','button','checkbox','radio','file'].includes(type)) return;
            const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
            const name = (el.getAttribute('name') || el.id || el.getAttribute('placeholder') || '').toLowerCase();
            let kind = 'other';
            if (type === 'password' || ac.includes('password')) kind = 'password';
            else if (ac.includes('one-time-code') || name.includes('otp') || name.includes('totp') || name.includes('2fa') || name.includes('code')) kind = 'totp';
            else if (type === 'email' || ac.includes('username') || name.includes('email') || name.includes('user') || name.includes('login')) kind = 'username';
            const label = el.getAttribute('aria-label') || el.getAttribute('placeholder') || el.getAttribute('name') || type;
            const selector = el.id ? ('#' + CSS.escape(el.id)) : (`input:nth-of-type(${idx + 1})`);
            out.push({ id: String(idx), label: String(label), fieldKind: kind, selector });
          });
          return JSON.stringify(out.slice(0, 12));
        })();
        """
        do {
            let result = try await webView.callAsyncJavaScript(
                js,
                arguments: [:],
                in: nil,
                contentWorld: .defaultClient
            )
            if let str = result as? String,
               let data = str.data(using: .utf8),
               let raw = try? JSONSerialization.jsonObject(with: data) as? [[String: String]] {
                detectedFields = raw.compactMap { dict in
                    guard let id = dict["id"],
                          let label = dict["label"],
                          let kind = dict["fieldKind"],
                          let sel = dict["selector"] else { return nil }
                    return StagedMobileField(id: id, label: label, fieldKind: kind, selector: sel)
                }
            }
        } catch {
            detectedFields = []
        }
    }

    /// Applies Face ID-approved `@vault` fills strictly inside `WKContentWorld.defaultClient`.
    func applyVaultFill(username: String?, password: String?, totp: String?) async -> Int {
        guard let webView else { return 0 }
        let js = """
        let count = 0;
        const fill = (el, val) => {
          if (!el || !val) return false;
          const proto = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
          if (proto && proto.set) { proto.set.call(el, val); } else { el.value = val; }
          el.dispatchEvent(new Event('input', { bubbles: true }));
          el.dispatchEvent(new Event('change', { bubbles: true }));
          return true;
        };
        const inputs = Array.from(document.querySelectorAll('input'));
        for (const el of inputs) {
          const type = (el.getAttribute('type') || 'text').toLowerCase();
          const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
          const hint = ((el.name || '') + ' ' + (el.id || '') + ' ' + (el.placeholder || '')).toLowerCase();
          if (password && (type === 'password' || ac.includes('password'))) {
            if (fill(el, password)) count++;
          } else if (totp && (ac.includes('one-time-code') || hint.includes('otp') || hint.includes('2fa') || hint.includes('code'))) {
            if (fill(el, totp)) count++;
          } else if (username && (type === 'email' || ac.includes('username') || hint.includes('email') || hint.includes('user'))) {
            if (fill(el, username)) count++;
          }
        }
        return count;
        """
        do {
            let res = try await webView.callAsyncJavaScript(
                js,
                arguments: [
                    "username": username ?? "",
                    "password": password ?? "",
                    "totp": totp ?? ""
                ],
                in: nil,
                contentWorld: .defaultClient
            )
            return (res as? Int) ?? 0
        } catch {
            return 0
        }
    }

    func purgeWafCookies(for profile: MobileProfile) async -> Int {
        let store = WKWebsiteDataStore(forIdentifier: profile.id)
        let cookies = await store.httpCookieStore.allCookies()
        var removed = 0
        for cookie in cookies where HollowWAFHygiene.isWafCookieName(cookie.name) {
            await store.httpCookieStore.deleteCookie(cookie)
            removed += 1
        }
        lastWafPurgeCount = removed
        return removed
    }

    func wipeContainer(for profile: MobileProfile) async {
        let store = WKWebsiteDataStore(forIdentifier: profile.id)
        await store.removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast)
    }

    // MARK: - WKNavigationDelegate

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        isLoading = true
        currentURLString = webView.url?.absoluteString ?? currentURLString
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        isLoading = false
        currentURLString = webView.url?.absoluteString ?? currentURLString
        pageTitle = webView.title ?? "Hollow Mobile"
        canGoBack = webView.canGoBack
        canGoForward = webView.canGoForward
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        isLoading = false
    }
}

private struct IsolatedWKWebViewRepresentable: UIViewRepresentable {
    let profile: MobileProfile
    let proxyPassword: String?
    let controller: IsolatedBrowserController

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = controller.configureDataStore(for: profile, proxyPassword: proxyPassword)
        config.allowsInlineMediaPlayback = true

        let webView = WKWebView(frame: .zero, configuration: config)
        webView.navigationDelegate = controller
        webView.allowsBackForwardNavigationGestures = true
        if let ua = profile.customUserAgent, !ua.isEmpty {
            webView.customUserAgent = ua
        }
        controller.webView = webView
        controller.activeProfileId = profile.id

        if let url = URL(string: profile.homepage) {
            controller.currentURLString = url.absoluteString
            webView.load(URLRequest(url: url))
        }
        return webView
    }

    func updateUIView(_ uiView: WKWebView, context: Context) {
        controller.webView = uiView
    }
}

struct IsolatedBrowserView: View {
    @Bindable var store: HollowAppStore
    @State private var controller = IsolatedBrowserController()
    @State private var urlDraft: String = ""
    @State private var showCoPilotSheet = false
    @State private var showProfilePicker = false

    private var activeProfile: MobileProfile {
        store.activeMobileProfile ?? MobileProfile(name: "Default Mobile")
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                // Isolated Profile Banner
                HStack(spacing: 8) {
                    Button {
                        showProfilePicker = true
                    } label: {
                        HStack(spacing: 6) {
                            Text(activeProfile.regionFlag)
                            Text(activeProfile.name)
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(HollowPalette.text)
                            Image(systemName: "chevron.down")
                                .font(.caption2)
                                .foregroundStyle(HollowPalette.textDim)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(HollowPalette.elevated)
                        .clipShape(Capsule())
                    }
                    .buttonStyle(.plain)

                    if let proxy = activeProfile.proxy {
                        Label(proxy.kind.label, systemImage: "shield.lefthalf.filled")
                            .font(.caption2.monospaced().weight(.semibold))
                            .foregroundStyle(HollowPalette.live)
                    } else {
                        Label("Isolated Store", systemImage: "lock.fill")
                            .font(.caption2.monospaced())
                            .foregroundStyle(HollowPalette.accent)
                    }

                    Spacer()

                    Menu {
                        Button {
                            Task {
                                let removed = await controller.purgeWafCookies(for: activeProfile)
                                store.showToast("Purged \(removed) WAF cookie\(removed == 1 ? "" : "s")")
                            }
                        } label: {
                            Label("Purge WAF Cookies", systemImage: "sparkles.rectangle.stack")
                        }

                        Button(role: .destructive) {
                            Task {
                                await controller.wipeContainer(for: activeProfile)
                                store.showToast("Wiped storage for \(activeProfile.name)")
                            }
                        } label: {
                            Label("Wipe Container Storage", systemImage: "trash")
                        }
                    } label: {
                        Image(systemName: "shield.checkered")
                            .foregroundStyle(HollowPalette.text)
                            .padding(6)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(HollowPalette.panel)

                // Per-Profile Isolated WKWebView (keyed by profile.id so container switches cleanly)
                IsolatedWKWebViewRepresentable(
                    profile: activeProfile,
                    proxyPassword: activeProfile.proxy?.keychainSecretId.flatMap { HollowKeychain.getString(account: $0) },
                    controller: controller
                )
                .id(activeProfile.id)
                .ignoresSafeArea(.container, edges: [])

                // Bottom Hollow Calm URL & Co-Pilot Bar
                HStack(spacing: 8) {
                    Button { controller.webView?.goBack() } label: {
                        Image(systemName: "chevron.left")
                    }
                    .disabled(!controller.canGoBack)

                    Button { controller.webView?.goForward() } label: {
                        Image(systemName: "chevron.right")
                    }
                    .disabled(!controller.canGoForward)

                    TextField("Enter URL…", text: $urlDraft)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                        .submitLabel(.go)
                        .font(.subheadline)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 7)
                        .background(HollowPalette.elevated)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .onSubmit {
                            controller.navigate(to: urlDraft)
                        }

                    Button {
                        if controller.isLoading {
                            controller.webView?.stopLoading()
                        } else {
                            controller.webView?.reload()
                        }
                    } label: {
                        Image(systemName: controller.isLoading ? "xmark" : "arrow.clockwise")
                    }

                    Button {
                        Task {
                            await controller.scanFormFieldsInIsolatedWorld()
                            showCoPilotSheet = true
                        }
                    } label: {
                        Image(systemName: "sparkles")
                            .font(.subheadline.weight(.semibold))
                            .padding(8)
                            .background(HollowPalette.accent.opacity(0.2))
                            .foregroundStyle(HollowPalette.accent)
                            .clipShape(Circle())
                    }
                    .accessibilityLabel("Open Mobile Co-Pilot")
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
                .background(HollowPalette.panel)
                .overlay(Rectangle().frame(height: 1).foregroundStyle(HollowPalette.stroke), alignment: .top)
            }
            .background(HollowPalette.void)
            .navigationBarHidden(true)
            .onAppear {
                urlDraft = activeProfile.homepage
            }
            .onChange(of: controller.currentURLString) { _, newURL in
                urlDraft = newURL
            }
            .sheet(isPresented: $showCoPilotSheet) {
                MobileCoPilotSheet(store: store, controller: controller, profile: activeProfile)
                    .presentationDetents([.medium, .large])
            }
            .confirmationDialog("Switch Isolated Profile", isPresented: $showProfilePicker) {
                ForEach(store.mobileProfiles) { prof in
                    Button("\(prof.regionFlag) \(prof.name)") {
                        store.activeMobileProfileId = prof.id
                        urlDraft = prof.homepage
                    }
                }
            }
        }
    }
}

private struct MobileCoPilotSheet: View {
    @Bindable var store: HollowAppStore
    let controller: IsolatedBrowserController
    let profile: MobileProfile
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                Section("Isolated-World DOM Probe (WKContentWorld.defaultClient)") {
                    if controller.detectedFields.isEmpty {
                        Text("No form fields detected on this page yet. Navigate to a login or checkout form and tap Rescan.")
                            .font(.caption)
                            .foregroundStyle(HollowPalette.textDim)
                    } else {
                        ForEach(controller.detectedFields) { field in
                            HStack {
                                Image(systemName: field.fieldKind == "password" ? "key.fill" : (field.fieldKind == "totp" ? "timer" : "textformat"))
                                    .foregroundStyle(HollowPalette.accent)
                                VStack(alignment: .leading) {
                                    Text(field.label)
                                        .font(.subheadline)
                                    Text("Staged slot · \(field.fieldKind)")
                                        .font(.caption2.monospaced())
                                        .foregroundStyle(HollowPalette.textDim)
                                }
                            }
                        }
                    }
                }

                Section("StageFills from @vault (Face ID Required)") {
                    ForEach(store.localVaultItems) { item in
                        Button {
                            Task {
                                let ok = await HollowBiometrics.authenticate(reason: "Fill @vault:\(item.alias) into \(profile.name)")
                                guard ok else { return }
                                let pw = HollowKeychain.getString(account: store.vaultPasswordAccount(item.id))
                                let totp = store.totpCode(for: item)?.code
                                let count = await controller.applyVaultFill(username: item.username, password: pw, totp: totp)
                                store.showToast("Filled \(count) field\(count == 1 ? "" : "s") from @vault:\(item.alias)")
                                dismiss()
                            }
                        } label: {
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("@vault:\(item.alias)")
                                        .font(.subheadline.monospaced().weight(.semibold))
                                        .foregroundStyle(HollowPalette.text)
                                    Text("\(item.username) · \(item.origin)")
                                        .font(.caption)
                                        .foregroundStyle(HollowPalette.textDim)
                                }
                                Spacer()
                                Label("Fill", systemImage: "faceid")
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(HollowPalette.live)
                            }
                        }
                    }
                }
            }
            .navigationTitle("Mobile Co-Pilot")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Rescan") {
                        Task { await controller.scanFormFieldsInIsolatedWorld() }
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}
