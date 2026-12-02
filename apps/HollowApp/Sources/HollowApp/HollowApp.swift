//
//  HollowApp.swift
//  Hollow
//
//  Entry point.
//
//  Quitting is the interesting part. `applicationWillTerminate` is synchronous
//  and the process dies the moment it returns, but stopping browsers and the
//  server are both network round trips. The supported way to get "async work
//  before the app goes away" is to answer `.terminateLater` and call
//  `reply(toApplicationShouldTerminate:)` when the work is done. A hard
//  timeout keeps a wedged browser from making the app unquittable.
//

import SwiftUI

@main
struct HollowApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    var body: some Scene {
        WindowGroup("Hollow") {
            ContentView(model: delegate.model)
                .frame(minWidth: 980, minHeight: 600)
                .task {
                    let autoStart = UserDefaults.standard.object(forKey: HollowPrefs.autoStartServer) as? Bool ?? true
                    if autoStart {
                        await delegate.model.startServer()
                    }
                }
        }
        .defaultSize(width: 1180, height: 720)
        // The app draws its own title strip, so the system one is removed.
        // Window dragging is owned by StatusBand (WindowDragGesture /
        // performDrag) — never isMovableByWindowBackground, which steals
        // mouseDown from SwiftUI ButtonStyle/Menu controls on the Profiles tab.
        .windowStyle(.hiddenTitleBar)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("New Profile") {
                    delegate.model.requestCreateProfile()
                }
                .keyboardShortcut("n", modifiers: .command)
                .disabled(!delegate.model.serverState.isRunning)
            }
            CommandGroup(after: .newItem) {
                Button("Refresh") {
                    Task { await delegate.model.refresh() }
                }
                .keyboardShortcut("r", modifiers: .command)
                .disabled(!delegate.model.serverState.isRunning)
            }
            CommandGroup(after: .toolbar) {
                Button("Show/Hide Sidebar") { delegate.model.toggleSidebarRequest += 1 }
                    .keyboardShortcut("s", modifiers: [.control, .command])
            }
            CommandGroup(after: .textEditing) {
                Button("Find Profiles") { delegate.model.focusProfileSearch += 1 }
                    .keyboardShortcut("f", modifiers: .command)
            }
            CommandMenu("Go") {
                Button("Quick Jump…") { delegate.model.showQuickJump = true }
                    .keyboardShortcut("k", modifiers: .command)
                Divider()
                Button("Overview") { delegate.model.navRequest = .overview }
                    .keyboardShortcut("0", modifiers: [.command, .option])
                Button("All Profiles") { delegate.model.navRequest = .allProfiles }
                    .keyboardShortcut("l", modifiers: [.command, .shift])
                Button("Agents") { delegate.model.navRequest = .agents }
                Button("Proxies") { delegate.model.navRequest = .proxies }
                Button("Identities") { delegate.model.navRequest = .identities }
                Button("Archives") { delegate.model.navRequest = .archives }
            }
            CommandMenu("Profile") {
                let model = delegate.model
                let selected = model.selectedProfileId
                let running = selected.map { model.running[$0] != nil } ?? false
                Button("Launch") {
                    let themed = UserDefaults.standard.bool(forKey: HollowPrefs.defaultLaunchThemed)
                    Task { await model.launchSelected(themed: themed) }
                }
                .keyboardShortcut(.return, modifiers: .command)
                .disabled(selected == nil || running || !model.serverState.isRunning)
                Button("Stop") { Task { await model.stopSelected() } }
                    .keyboardShortcut(".", modifiers: .command)
                    .disabled(!running)
                Button("Run Setup Check") {
                    if let id = selected { Task { await model.auditCoherence(profileId: id) } }
                }
                .keyboardShortcut("k", modifiers: [.command, .shift])
                .disabled(selected == nil || !model.serverState.isRunning)
                Button("Duplicate") {
                    if let id = selected { Task { await model.duplicateProfile(id: id) } }
                }
                .keyboardShortcut("d", modifiers: .command)
                .disabled(selected == nil || !model.serverState.isRunning)
                Divider()
                ForEach(Array(ProfileDetailTab.allCases.enumerated()), id: \.element) { index, tab in
                    Button(tab.title) { model.profileTabRequest = tab }
                        .keyboardShortcut(KeyEquivalent(Character("\(index + 1)")), modifiers: .command)
                        .disabled(selected == nil)
                }
                Divider()
                // No ⌘⌫ here: a menu shortcut would steal "delete to line
                // start" from every text field in the window.
                Button("Delete…") {
                    if let id = selected { model.deleteRequestProfileId = id }
                }
                .disabled(selected == nil)
            }
            CommandGroup(replacing: .help) {
                Button("Hollow Help") { delegate.model.navRequest = .help }
            }
        }

        Settings {
            SettingsView(model: delegate.model)
        }
        MenuBarExtra("Hollow agent", systemImage: "sparkle") {
            AgentNeedsYouMenu(model: delegate.model)
        }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let model = AppModel()

    /// Long enough for a stop call over loopback, short enough that a wedged
    /// child process never holds the app open.
    private let shutdownGrace: Duration = .seconds(8)

    func applicationDidFinishLaunching(_ notification: Notification) {
        AgentNeedsYou.shared.start(observing: model)
        for window in NSApp.windows {
            // Do NOT set isMovableByWindowBackground. With hidden titlebar +
            // custom SlabButtonStyle / Menu labels, AppKit treats control
            // mouseDowns as window drags, so Launch/Save/Stop/subnav/toolbar
            // appear dead. StatusBand uses an explicit drag handle instead.
            window.isMovableByWindowBackground = false
            window.titlebarAppearsTransparent = true
            window.backgroundColor = .black
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        let confirmLive = UserDefaults.standard.object(forKey: HollowPrefs.confirmQuitWhenLive) as? Bool ?? true
        let liveCount = model.running.count
        let dirty = model.hasAnyDirtyDraft

        if dirty || (liveCount > 0 && confirmLive) {
            let alert = NSAlert()
            alert.alertStyle = .warning
            if dirty && liveCount > 0 && confirmLive {
                alert.messageText = "Quit Hollow?"
                alert.informativeText = "You have unsaved edits, and \(liveCount) browser\(liveCount == 1 ? "" : "s") still running. Quitting drops unsaved edits and stops browsers and the local server."
            } else if dirty {
                alert.messageText = "Discard unsaved changes and quit?"
                alert.informativeText = "You have unsaved edits in Hollow. Quitting drops them and stops the local server."
            } else {
                alert.messageText = "Quit while browsers are live?"
                alert.informativeText = "\(liveCount) browser\(liveCount == 1 ? "" : "s") still running. Quitting stops them, then the local server."
            }
            alert.addButton(withTitle: "Quit")
            alert.addButton(withTitle: "Cancel")
            if alert.runModal() != .alertFirstButtonReturn {
                return .terminateCancel
            }
            if let id = model.dirtyProfileDraftId {
                model.noteProfileDraftDirty(profileId: id, dirty: false)
            }
            model.noteProxyDraftDirty(false)
            model.noteIdentityDraftDirty(false)
        }

        let model = model
        let grace = shutdownGrace
        Task { @MainActor in
            await Self.shutdownThenReply(model: model, grace: grace)
        }
        return .terminateLater
    }

    /// Waits for shutdown, but never longer than the grace period.
    ///
    /// Written as a one-shot continuation rather than a task group: whichever of
    /// the work and the timer lands first resumes it, and the other is
    /// cancelled. A wedged browser must not be able to hold the app open.
    private static func shutdownThenReply(model: AppModel, grace: Duration) async {
        await withCheckedContinuation { continuation in
            let once = OneShot(continuation)
            Task { @MainActor in
                await model.shutdown()
                once.resume()
            }
            Task {
                try? await Task.sleep(for: grace)
                once.resume()
            }
        }
        NSApp.reply(toApplicationShouldTerminate: true)
    }
}

/// Resumes a continuation at most once.
///
/// The two racing tasks are the whole design here, so "exactly once" is a
/// correctness requirement rather than a nicety; a double resume would trap.
private final class OneShot: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<Void, Never>?
    private var fired = false

    init(_ continuation: CheckedContinuation<Void, Never>) {
        self.continuation = continuation
    }

    func resume() {
        lock.lock()
        defer { lock.unlock() }
        guard !fired else { return }
        fired = true
        let pending = continuation
        continuation = nil
        pending?.resume()
    }
}
