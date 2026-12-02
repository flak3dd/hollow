//
//  HollowiOSApp.swift
//  HollowiOS
//

import HollowKit
import SwiftUI

@main
struct HollowiOSApp: App {
    @State private var store = HollowAppStore()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            ZStack {
                RootShellView(store: store)
                    .blur(radius: store.isLocked ? 14 : 0)

                if store.isLocked {
                    lockOverlay
                }
            }
            .preferredColorScheme(store.appearance.colorScheme)
            .tint(HollowPalette.accent)
            .onOpenURL { url in
                Task { await store.handleDeepLink(url) }
            }
            .onChange(of: scenePhase) { _, phase in
                switch phase {
                case .active:
                    Task {
                        await store.refreshAll()
                        store.startSSE()
                    }
                case .background:
                    store.stopSSE()
                    if store.appLockEnabled {
                        store.isLocked = true
                    }
                default:
                    break
                }
            }
            .task {
                await store.refreshAll()
                store.startSSE()
            }
        }
    }

    private var lockOverlay: some View {
        ZStack {
            HollowPalette.void.opacity(0.94).ignoresSafeArea()
            VStack(spacing: 20) {
                HollowHexMark(size: 64)
                Text("HOLLOW")
                    .font(.system(size: 22, weight: .bold, design: .default))
                    .tracking(6)
                    .foregroundStyle(HollowPalette.text)
                Text("Protected with Face ID & Keychain")
                    .font(.subheadline)
                    .foregroundStyle(HollowPalette.textDim)
                Button {
                    Task { await store.unlockApp() }
                } label: {
                    Label("Unlock Workspace", systemImage: "faceid")
                        .font(.headline)
                        .padding(.horizontal, 24)
                        .padding(.vertical, 12)
                }
                .buttonStyle(.borderedProminent)
                .tint(HollowPalette.accent)
            }
            .padding(32)
        }
    }
}
