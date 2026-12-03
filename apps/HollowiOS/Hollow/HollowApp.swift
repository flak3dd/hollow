import SwiftUI

@main
struct HollowApp: App {
    @State private var store = WorkspaceStore()
    @State private var lock = AppLock()
    @Environment(\.scenePhase) private var scenePhase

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
                    Task { _ = try? await store.connectWithPairingURI(url.absoluteString) }
                }
                .onChange(of: scenePhase) { _, phase in
                    switch phase {
                    case .background: lock.lockIfNeeded()
                    case .active: lock.unlockIfNeeded()
                    default: break
                    }
                }
        }
    }
}
