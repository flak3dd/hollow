//
//  RootShellView.swift
//  HollowiOS
//
//  Adaptive Hollow Calm navigation: 4-tab bar on iPhone, NavigationSplitView
//  sidebar on iPadOS, plus a calm floating banner for pending `human_gate` approvals.
//

import HollowKit
import SwiftUI

struct RootShellView: View {
    @Bindable var store: HollowAppStore
    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        ZStack(alignment: .bottom) {
            if sizeClass == .regular {
                iPadShell
            } else {
                iPhoneShell
            }

            if let toast = store.toastMessage {
                toastPill(toast)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 76)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(.spring(response: 0.35, dampingFraction: 0.85), value: store.toastMessage)
    }

    private var iPhoneShell: some View {
        TabView(selection: $store.selectedTab) {
            FleetView(store: store)
                .tabItem {
                    Label(HollowTab.fleet.title, systemImage: HollowTab.fleet.systemImage)
                }
                .tag(HollowTab.fleet)

            AgentCockpitView(store: store)
                .tabItem {
                    Label(HollowTab.cockpit.title, systemImage: HollowTab.cockpit.systemImage)
                }
                .badge(store.pendingHumanGateTask != nil ? 1 : 0)
                .tag(HollowTab.cockpit)

            IsolatedBrowserView(store: store)
                .tabItem {
                    Label(HollowTab.browser.title, systemImage: HollowTab.browser.systemImage)
                }
                .tag(HollowTab.browser)

            VaultSettingsView(store: store)
                .tabItem {
                    Label(HollowTab.vault.title, systemImage: HollowTab.vault.systemImage)
                }
                .tag(HollowTab.vault)
        }
    }

    private var iPadShell: some View {
        NavigationSplitView {
            List(HollowTab.allCases, selection: Binding(
                get: { Optional(store.selectedTab) },
                set: { if let v = $0 { store.selectedTab = v } }
            )) { tab in
                HStack {
                    Label(tab.title, systemImage: tab.systemImage)
                    Spacer()
                    if tab == .cockpit, store.pendingHumanGateTask != nil {
                        Circle()
                            .fill(HollowPalette.caution)
                            .frame(width: 8, height: 8)
                    }
                }
                .tag(tab)
            }
            .navigationTitle("Hollow")
            .scrollContentBackground(.hidden)
            .background(HollowPalette.void)
        } detail: {
            switch store.selectedTab {
            case .fleet:
                FleetView(store: store)
            case .cockpit:
                AgentCockpitView(store: store)
            case .browser:
                IsolatedBrowserView(store: store)
            case .vault:
                VaultSettingsView(store: store)
            }
        }
    }

    private func toastPill(_ text: String) -> some View {
        HStack(spacing: 8) {
            HollowStatusDot(color: HollowPalette.live, size: 7, pulsing: true)
            Text(text)
                .font(.caption.weight(.medium))
                .foregroundStyle(HollowPalette.text)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(HollowPalette.elevated)
        .overlay(Capsule().stroke(HollowPalette.strokeStrong, lineWidth: 1))
        .clipShape(Capsule())
        .shadow(color: .black.opacity(0.3), radius: 10, y: 4)
    }
}
