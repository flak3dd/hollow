import SwiftUI
import LocalAuthentication
import Network
import UniformTypeIdentifiers
import WidgetKit

// MARK: - App lock (Face ID / passcode)

/// Optional lock over the whole workspace. When enabled, the app locks as
/// soon as it leaves the foreground and asks for Face ID (with passcode
/// fallback) when it comes back.
@Observable
final class AppLock {
    private static let key = "hollow.lock.enabled"
    private(set) var isEnabled: Bool
    private(set) var isLocked = false

    init() {
        isEnabled = UserDefaults.standard.object(forKey: Self.key) as? Bool ?? false
    }

    func setEnabled(_ on: Bool) {
        isEnabled = on
        UserDefaults.standard.set(on, forKey: Self.key)
        if !on { isLocked = false }
    }

    func lockIfNeeded() {
        guard isEnabled else { return }
        isLocked = true
    }

    /// Prompts for Face ID (or the passcode when biometrics fail). If the
    /// device has no passcode at all, the lock lifts — trapping someone out
    /// of an unsecured phone would help nobody.
    func unlockIfNeeded() {
        guard isEnabled, isLocked else { return }
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            isLocked = false
            return
        }
        Task {
            do {
                try await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: "Unlock Hollow")
                isLocked = false
            } catch {
                // Stay locked; the Unlock button retries.
            }
        }
    }
}

struct LockScreen: View {
    @Environment(AppLock.self) private var lock

    var body: some View {
        VStack(spacing: 22) {
            Spacer()
            Image("HollowMark")
                .resizable()
                .scaledToFit()
                .frame(width: 76, height: 76)
                .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
            Text("Hollow is locked").font(Typo.title).foregroundStyle(Palette.text)
            Text("Unlock with Face ID or your passcode to see your workspace.")
                .font(Typo.small).foregroundStyle(Palette.textSecondary)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 44)
            Button { lock.unlockIfNeeded() } label: {
                Label("Unlock", systemImage: "faceid")
            }
            .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
            .padding(.top, 6)
            Spacer()
            Spacer()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(HollowBackdrop().ignoresSafeArea())
        .onAppear { lock.unlockIfNeeded() }
    }
}

// MARK: - Exit IP history

nonisolated struct EgressEntry: Codable, Sendable, Identifiable {
    var date: Date
    var ip: String
    var country: String?
    var proxyName: String
    var id: Date { date }
}

/// The last exit IPs seen for a profile in the on-phone browser, newest
/// first. Kept in UserDefaults, capped at 30 entries.
nonisolated enum EgressHistory {
    private static func key(_ scope: String, _ profileId: String) -> String {
        "hollow.phone.egress.\(scope)|\(profileId)"
    }

    static func entries(scope: String, profileId: String) -> [EgressEntry] {
        guard let data = UserDefaults.standard.data(forKey: key(scope, profileId)),
              let list = try? JSONDecoder().decode([EgressEntry].self, from: data) else { return [] }
        return list
    }

    static func record(_ egress: PhoneBrowserEngine.Egress, proxyName: String, scope: String, profileId: String) {
        var list = entries(scope: scope, profileId: profileId)
        list.insert(EgressEntry(date: .now, ip: egress.ip, country: egress.country, proxyName: proxyName), at: 0)
        if list.count > 30 { list.removeLast(list.count - 30) }
        if let data = try? JSONEncoder().encode(list) {
            UserDefaults.standard.set(data, forKey: key(scope, profileId))
        }
    }

    static func clear(scope: String, profileId: String) {
        UserDefaults.standard.removeObject(forKey: key(scope, profileId))
    }
}

// MARK: - Identity override for the on-phone browser

/// Per-profile identity tweaks applied only in the iPhone browser, on top of
/// whatever the profile's server identity says. Empty fields mean "keep the
/// server value".
nonisolated struct PhoneIdentityOverride: Codable, Sendable, Equatable {
    var enabled: Bool
    var userAgent: String
    var languages: String
    var timezone: String
    var latitude: String
    var longitude: String
    var homepage: String

    static let `default` = PhoneIdentityOverride(enabled: true, userAgent: "", languages: "", timezone: "", latitude: "", longitude: "", homepage: "")

    static func key(_ scope: String, _ profileId: String) -> String {
        "hollow.phone.identity.\(scope)|\(profileId)"
    }

    static func load(scope: String, profileId: String) -> PhoneIdentityOverride? {
        guard let data = UserDefaults.standard.data(forKey: key(scope, profileId)) else { return nil }
        return try? JSONDecoder().decode(PhoneIdentityOverride.self, from: data)
    }

    func save(scope: String, profileId: String) {
        let data = (try? JSONEncoder().encode(self)) ?? Data()
        UserDefaults.standard.set(data, forKey: Self.key(scope, profileId))
    }

    static func remove(scope: String, profileId: String) {
        UserDefaults.standard.removeObject(forKey: key(scope, profileId))
    }

    var languageList: [String] {
        languages.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
    }
}

/// Edits the override for one profile. "Reset to server identity" removes it.
struct PhoneIdentityOverrideSheet: View {
    @Environment(\.dismiss) private var dismiss
    let scope: String
    let profileId: String

    @State private var override = PhoneIdentityOverride.default
    @State private var loaded = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Toggle("Use these values on this iPhone", isOn: $override.enabled)
                } footer: {
                    Text("Only the on-phone browser uses these. The browser on your server keeps the profile's own identity.")
                }
                Section("Identity") {
                    TextField("User agent (empty keeps the profile's)", text: $override.userAgent, axis: .vertical)
                        .font(Typo.monoSmall)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().lineLimit(2...4)
                    TextField("Languages, comma separated (en-AU, en)", text: $override.languages)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().font(Typo.mono)
                    TextField("Time zone (e.g. Australia/Melbourne)", text: $override.timezone)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().font(Typo.mono)
                }
                Section("Location shown to sites") {
                    TextField("Latitude", text: $override.latitude).keyboardType(.numbersAndPunctuation).font(Typo.mono)
                    TextField("Longitude", text: $override.longitude).keyboardType(.numbersAndPunctuation).font(Typo.mono)
                }
                Section {
                    TextField("Homepage (https://…)", text: $override.homepage)
                        .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled().font(Typo.mono)
                } footer: {
                    Text("The page that opens when this profile starts browsing on this iPhone.")
                }
                Section {
                    Button("Reset to the profile's own identity", role: .destructive) {
                        PhoneIdentityOverride.remove(scope: scope, profileId: profileId)
                        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                        dismiss()
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle("iPhone identity")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        override.save(scope: scope, profileId: profileId)
                        UINotificationFeedbackGenerator().notificationOccurred(.success)
                        dismiss()
                    }
                }
            }
            .onAppear {
                guard !loaded else { return }
                loaded = true
                override = PhoneIdentityOverride.load(scope: scope, profileId: profileId) ?? .default
            }
        }
        .tint(Palette.accent)
    }
}

// MARK: - Pinned profiles

nonisolated enum PinnedProfiles {
    private static func key(_ scope: String) -> String { "hollow.phone.pinned.\(scope)" }

    static func ids(scope: String) -> Set<String> {
        Set(UserDefaults.standard.stringArray(forKey: key(scope)) ?? [])
    }

    static func isPinned(_ id: String, scope: String, in pinned: Set<String>) -> Bool {
        pinned.contains(id)
    }

    static func toggle(_ id: String, scope: String) -> Set<String> {
        var pinned = ids(scope: scope)
        if pinned.contains(id) { pinned.remove(id) } else { pinned.insert(id) }
        UserDefaults.standard.set(Array(pinned), forKey: key(scope))
        return pinned
    }
}

// MARK: - Proxy health dashboard

struct ProxyHealthCheck: Identifiable {
    enum Outcome: Equatable {
        case pending
        case skipped(String)
        case working(ip: String, country: String?, ms: Int)
        case failed(String)

        static func == (lhs: Outcome, rhs: Outcome) -> Bool {
            switch (lhs, rhs) {
            case (.pending, .pending): true
            case (.skipped(let a), .skipped(let b)): a == b
            case (.failed(let a), .failed(let b)): a == b
            case (.working(let a, let b, let c), .working(let d, let e, let f)): a == d && b == e && c == f
            default: false
            }
        }
    }

    let id = UUID()
    let name: String
    let source: String
    let expectedCountry: String?
    var outcome: Outcome
}

/// Tests every proxy that matters to the iPhone: the ones defined on the
/// phone, plus the server's proxies using the sign-in saved on this phone.
struct ProxyHealthSheet: View {
    @Environment(WorkspaceStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var checks: [ProxyHealthCheck] = []
    @State private var pending = 0
    @State private var ranOnce = false

    private var summary: String? {
        guard ranOnce, pending == 0, !checks.isEmpty else { return nil }
        let ok = checks.filter { if case .working = $0.outcome { return true } else { return false } }.count
        let bad = checks.filter { if case .failed = $0.outcome { return true } else { return false } }.count
        var parts = ["\(ok) working"]
        if bad > 0 { parts.append("\(bad) down") }
        let skipped = checks.filter { if case .skipped = $0.outcome { return true } else { return false } }.count
        if skipped > 0 { parts.append("\(skipped) skipped") }
        return parts.joined(separator: " · ")
    }

    var body: some View {
        NavigationStack {
            List {
                if let summary {
                    Section {
                        HStack(spacing: 8) {
                            Image(systemName: "stethoscope").foregroundStyle(Palette.accent)
                            Text(summary).font(Typo.small).foregroundStyle(Palette.textSecondary)
                        }
                    }
                }
                Section {
                    if checks.isEmpty && !running {
                        Button { runAll() } label: { Label("Test all proxies", systemImage: "bolt.horizontal") }
                    }
                    ForEach(checks) { check in
                        row(check)
                    }
                } footer: {
                    Text("Server proxies are tested with the username and password saved on this iPhone. Direct machine-only proxies (localhost) can't be tested from here.")
                }
            }
            .scrollContentBackground(.hidden)
            .background(Palette.base)
            .navigationTitle("Proxy health")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { Button("Close") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if running { ProgressView() } else {
                        Button { runAll() } label: { Label("Re-test", systemImage: "arrow.clockwise") }
                    }
                }
            }
            .onAppear { if !ranOnce { runAll() } }
        }
        .tint(Palette.accent)
    }

    private var running: Bool { pending > 0 }

    private func row(_ check: ProxyHealthCheck) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                switch check.outcome {
                case .pending: ProgressView().controlSize(.small)
                case .skipped: Image(systemName: "minus.circle").foregroundStyle(Palette.textTertiary)
                case .working: Image(systemName: "checkmark.circle.fill").foregroundStyle(Palette.live)
                case .failed: Image(systemName: "xmark.circle.fill").foregroundStyle(Palette.failed)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(check.name).font(Typo.body.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
                    HStack(spacing: 6) {
                        PillBadge(text: check.source.uppercased(), tint: check.source == "iPhone" ? Palette.live : Palette.textSecondary)
                        if let c = check.expectedCountry, !c.isEmpty { PillBadge(text: "EXPECTS \(c)", tint: Palette.textSecondary) }
                    }
                }
                Spacer()
                if case .working(_, _, let ms) = check.outcome {
                    Text("\(ms) ms").font(Typo.monoSmall).foregroundStyle(Palette.textSecondary)
                }
            }
            switch check.outcome {
            case .working(let ip, let country, _):
                HStack(spacing: 8) {
                    Text("Exit \(ip)").font(Typo.monoSmall).foregroundStyle(Palette.textSecondary)
                    if let c = country { Text("· \(c)").font(Typo.monoSmall).foregroundStyle(Palette.textSecondary) }
                    if let exp = check.expectedCountry, let c = country, !exp.isEmpty, exp.uppercased() != c.uppercased() {
                        Label("Expected \(exp.uppercased())", systemImage: "exclamationmark.triangle.fill")
                            .font(Typo.caption).foregroundStyle(Palette.starting)
                    }
                }
            case .skipped(let why):
                Text(why).font(Typo.caption).foregroundStyle(Palette.textTertiary)
            case .failed(let message):
                Text(message).font(Typo.caption).foregroundStyle(Palette.failed).lineLimit(2)
            case .pending:
                EmptyView()
            }
        }
        .padding(.vertical, 3)
    }

    private func runAll() {
        var targets: [(name: String, source: String, expected: String?, config: ProxyConfiguration?)] = []
        for p in PhoneProxyStore.shared.proxies {
            targets.append((p.name, "iPhone", p.expectedCountry,
                            PhoneBrowserEngine.configuration(for: p, credential: PhoneProxyStore.shared.credential(for: p.id))))
        }
        for p in store.proxies {
            if let problem = PhoneBrowserEngine.phoneProblem(for: p) {
                checks.append(ProxyHealthCheck(name: p.name, source: "Server", expectedCountry: p.expectedCountry, outcome: .skipped(problem)))
            } else {
                targets.append((p.name, "Server", p.expectedCountry,
                                PhoneBrowserEngine.configuration(for: p, credential: ProxyCredentialStore.read(proxyId: p.id, scope: store.phoneScope))))
            }
        }
        ranOnce = true
        pending = targets.count
        for t in targets {
            checks.append(ProxyHealthCheck(name: t.name, source: t.source, expectedCountry: t.expected, outcome: .pending))
        }
        for (offset, target) in targets.enumerated() {
            let index = checks.count - targets.count + offset
            Task {
                let started = ContinuousClock.now
                do {
                    let e = try await PhoneBrowserEngine.checkEgress(proxy: target.config)
                    let ms = Int((ContinuousClock.now - started).components.seconds * 1000
                                 + (ContinuousClock.now - started).components.attoseconds / 1_000_000_000_000_000)
                    if checks.indices.contains(index) {
                        withAnimation(.snappy) { checks[index].outcome = .working(ip: e.ip, country: e.country, ms: ms) }
                    }
                } catch {
                    if checks.indices.contains(index) {
                        withAnimation(.snappy) { checks[index].outcome = .failed(describe(error)) }
                    }
                }
                pending -= 1
            }
        }
    }
}

// MARK: - Share sheet (used for finished downloads)

struct ActivityView: UIViewControllerRepresentable {
    let items: [Any]

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }

    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}

struct DownloadShare: Identifiable {
    let id = UUID()
    let url: URL
}

// MARK: - Widget snapshot (app side)

/// Written by the app, read by the StatusWidget extension through the shared
/// App Group. The widget target carries its own copy of this shape.
nonisolated struct WidgetSnapshot: Codable, Sendable {
    enum StatusKind: String, Codable, Sendable {
        case live, checking, failed, sample, idle
    }

    var statusKind: StatusKind
    var host: String
    var profileCount: Int
    var liveCount: Int
    var updatedAt: Date
    var taskLiveCount: Int? = nil
    var waitingCount: Int? = nil
}

nonisolated enum WidgetPublisher {
    static let appGroup = "group.com.hollowbrowser.ios"
    static let snapshotKey = "hollow.widget.snapshot"

    static func publish(statusKind: WidgetSnapshot.StatusKind, host: String, profileCount: Int, liveCount: Int,
                        taskLiveCount: Int = 0, waitingCount: Int = 0) {
        let defaults = UserDefaults(suiteName: appGroup)
        let previous = defaults?.data(forKey: snapshotKey).flatMap { try? JSONDecoder().decode(WidgetSnapshot.self, from: $0) }
        let snapshot = WidgetSnapshot(statusKind: statusKind, host: host, profileCount: profileCount,
                                      liveCount: liveCount, updatedAt: .now,
                                      taskLiveCount: taskLiveCount, waitingCount: waitingCount)
        guard let data = try? JSONEncoder().encode(snapshot) else { return }
        defaults?.set(data, forKey: snapshotKey)
        // Only wake the widgets when something they show actually changed.
        let changed = previous.map {
            $0.statusKind != statusKind || $0.host != host || $0.profileCount != profileCount
                || $0.liveCount != liveCount || $0.taskLiveCount != taskLiveCount || $0.waitingCount != waitingCount
        } ?? true
        if changed { WidgetCenter.shared.reloadAllTimelines() }
    }
}
