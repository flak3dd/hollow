import SwiftUI

@main
struct HollowApp: App {
    @State private var store = WorkspaceStore()

    var body: some Scene {
        WindowGroup {
            ContentView()
                .environment(store)
                .tint(Palette.accent)
                .onOpenURL { url in
                    Task { _ = try? await store.connectWithPairingURI(url.absoluteString) }
                }
        }
    }
}
