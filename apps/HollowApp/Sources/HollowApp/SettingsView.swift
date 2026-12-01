//
//  SettingsView.swift
//  Hollow
//
//  The standard macOS Settings window (⌘,). Preferences, the panel and
//  browser skin, the local server and its log live here rather than as
//  sidebar rows mixed in with profiles.
//

import SwiftUI

struct SettingsView: View {
    @Bindable var model: AppModel

    var body: some View {
        TabView {
            PreferencesView(model: model)
                .tabItem { Label("General", systemImage: "gearshape") }
            AppearanceView(model: model)
                .tabItem { Label("Skin", systemImage: "paintpalette") }
            ServerView(model: model)
                .tabItem { Label("Server", systemImage: "server.rack") }
            LogView(model: model)
                .tabItem { Label("Log", systemImage: "text.alignleft") }
        }
        .frame(minWidth: 760, idealWidth: 820, minHeight: 560, idealHeight: 640)
        .background(Palette.void)
    }
}
