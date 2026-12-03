import AppIntents
import SwiftUI

@main
struct HollowApp: App {
    @State private var store = WorkspaceStore()
    @State private var lock = AppLock()
    @Environment(\.scenePhase) private var scenePhase

    init() {
        AgentAlerts.shared.install()
        HollowShortcuts.updateAppShortcutParameters()
        #if DEBUG
        print("mailbox_selftest passed=\(MailboxCrypto.selfTestPassed)")
        let coherenceFailures = CoherenceEngine.selfTest()
        print("coherence_selftest passed=\(coherenceFailures.isEmpty) failures=\(coherenceFailures)")
        let pairingFailures = PairingSelfTest.run()
        print("pairing_selftest passed=\(pairingFailures.isEmpty) failures=\(pairingFailures)")
        #endif
    }

    var body: some Scene {
        WindowGroup {
            ContentView()
                .environment(store)
                .environment(lock)
                .tint(Palette.accent)
                .overlay {
                    if lock.isLocked { LockScreen().transition(.opacity) }
                }
                .animation(.easeOut(duration: 0.2), value: lock.isLocked)
                .onOpenURL { url in
                    // hollow://task/<id> comes from the Live Activity and Lock Screen widgets.
                    if url.scheme == "hollow", url.host() == "task" {
                        let id = url.lastPathComponent
                        if !id.isEmpty, id != "/" { store.openTaskRequest = id }
                        return
                    }
                    if url.scheme == "hollow", url.host() == "agents" {
                        store.openTaskRequest = ""
                        return
                    }
                    Task { _ = try? await store.connectWithPairingURI(url.absoluteString) }
                }
                .task { await AgentCommands.drainPending() }
                .task {
                    // A pinned machine always opens at launch.
                    let registry = MachineRegistry.shared
                    if store.mode == .live, let pinned = registry.machine(id: registry.pinnedId),
                       pinned.url != store.serverURL {
                        await store.open(pinned)
                    }
                }
                .task(id: scenePhase) {
                    // Health, routing and other machines' queues, about every 30 s while open.
                    guard scenePhase == .active else { return }
                    while !Task.isCancelled {
                        if store.mode == .live { await store.checkMachines() }
                        try? await Task.sleep(for: .seconds(30))
                    }
                }
                .onChange(of: scenePhase) { _, phase in
                    switch phase {
                    case .background:
                        lock.lockIfNeeded()
                        if store.liveTaskCount > 0 { BackgroundGrace.begin() }
                    case .active:
                        lock.unlockIfNeeded()
                        BackgroundGrace.end()
                        Task { await AgentCommands.drainPending() }
                    default: break
                    }
                }
        }
    }
}
