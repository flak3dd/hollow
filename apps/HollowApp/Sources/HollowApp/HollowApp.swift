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
        let initialSize = AppDelegate.preferredInitialWindowSize()
        WindowGroup("Hollow") {
            ContentView(model: delegate.model)
                .frame(minWidth: 920, minHeight: 580)
                .task {
                    if !delegate.model.isLicensed, delegate.model.trialRecord != nil {
                        await delegate.model.syncTrialWithServer()
                    }
                    if delegate.model.canUseApp {
                        if delegate.model.isLicensed {
                            Task { await delegate.model.verifyStoredLicenseInBackground() }
                        }
                        let autoStart = UserDefaults.standard.object(forKey: HollowPrefs.autoStartServer) as? Bool ?? true
                        if autoStart {
                            await delegate.model.startServer()
                        }
                    }
                }
        }
        .defaultSize(width: initialSize.width, height: initialSize.height)
        // The app draws its own clean sidebar and header drag regions, so the system title bar is hidden.
        // Never set isMovableByWindowBackground, which steals mouseDown from SwiftUI controls.
        .windowStyle(.hiddenTitleBar)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("New Profile") {
                    delegate.model.requestCreateProfile()
                }
                .keyboardShortcut("n", modifiers: .command)
                .disabled(!delegate.model.canUseApp || !delegate.model.serverState.isRunning)
                Button("Import Spreadsheet…") {
                    delegate.model.pendingImportSheet = true
                }
                .disabled(!delegate.model.canUseApp || !delegate.model.serverState.isRunning)
            }
            CommandGroup(after: .saveItem) {
                Button("Save Active Draft") {
                    delegate.model.requestSaveActiveDraft()
                }
                .keyboardShortcut("s", modifiers: .command)
                .disabled(!delegate.model.canUseApp || !delegate.model.serverState.isRunning || !delegate.model.hasAnyDirtyDraft)
            }
            CommandGroup(after: .newItem) {
                Button("Quick Jump…") {
                    delegate.model.toggleCommandPalette()
                }
                .keyboardShortcut("k", modifiers: .command)
                .disabled(!delegate.model.canUseApp)

                Button("All Profiles") {
                    delegate.model.pendingOpenFleetGrid = true
                }
                .keyboardShortcut("0", modifiers: .command)
                .disabled(!delegate.model.canUseApp)

                Button("Toggle Profile Settings") {
                    delegate.model.pendingToggleInspectorSequence &+= 1
                }
                .keyboardShortcut("i", modifiers: .command)
                .disabled(!delegate.model.canUseApp)

                Menu("Inspector Lenses") {
                    Button("Route Settings") { delegate.model.pendingInspectorLensJump = .route }
                        .keyboardShortcut("1", modifiers: .command)
                    Button("Device Settings") { delegate.model.pendingInspectorLensJump = .hardware }
                        .keyboardShortcut("2", modifiers: .command)
                    Button("Health & Coherence") { delegate.model.pendingInspectorLensJump = .coherence }
                        .keyboardShortcut("3", modifiers: .command)
                    Button("Cookies") { delegate.model.pendingInspectorLensJump = .cookies }
                        .keyboardShortcut("4", modifiers: .command)
                    Button("Custom AI Rules") { delegate.model.pendingInspectorLensJump = .agentMemory }
                        .keyboardShortcut("5", modifiers: .command)
                }
                .disabled(!delegate.model.canUseApp)

                Button("Delete Profile…") {
                    if let id = delegate.model.selectedProfileId {
                        delegate.model.requestDeleteProfile(id: id)
                    }
                }
                .keyboardShortcut(.delete, modifiers: .command)
                .disabled(!delegate.model.canUseApp || !delegate.model.serverState.isRunning || delegate.model.selectedProfileId == nil)

                Divider()

                Button("Refresh") {
                    Task { await delegate.model.refresh() }
                }
                .keyboardShortcut("r", modifiers: .command)
                .disabled(!delegate.model.canUseApp || !delegate.model.serverState.isRunning)
            }
            CommandGroup(replacing: .help) {
                Button("Hollow User Guide & Shortcuts") {
                    delegate.model.pendingOpenHelp = true
                }
                .keyboardShortcut("?", modifiers: .command)
            }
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

    private var windowObservers: [NSObjectProtocol] = []

    static func preferredInitialWindowSize() -> CGSize {
        if let visible = NSScreen.main?.visibleFrame, visible.width > 400, visible.height > 400 {
            let w = min(1280, max(920, visible.width - 48))
            let h = min(780, max(580, visible.height - 36))
            return CGSize(width: w, height: h)
        }
        return CGSize(width: 1280, height: 780)
    }

    static func fitWindowToVisibleScreen(_ window: NSWindow) {
        guard !window.styleMask.contains(.fullScreen) else { return }
        guard let screen = window.screen ?? NSScreen.main else { return }
        let visible = screen.visibleFrame
        guard visible.width >= 400, visible.height >= 400 else { return }

        var frame = window.frame
        var changed = false

        if frame.width > visible.width {
            frame.size.width = max(min(920, visible.width), visible.width - 24)
            changed = true
        }
        if frame.height > visible.height {
            frame.size.height = max(min(580, visible.height), visible.height - 16)
            changed = true
        }
        if frame.minX < visible.minX {
            frame.origin.x = visible.minX
            changed = true
        }
        if frame.maxX > visible.maxX {
            frame.origin.x = max(visible.minX, visible.maxX - frame.width)
            changed = true
        }
        if frame.minY < visible.minY {
            frame.origin.y = visible.minY
            changed = true
        }
        if frame.maxY > visible.maxY {
            frame.origin.y = max(visible.minY, visible.maxY - frame.height)
            changed = true
        }

        if changed {
            window.setFrame(frame, display: true, animate: false)
        }
    }

    private func configureAndFitWindow(_ window: NSWindow) {
        // Do NOT set isMovableByWindowBackground. With hidden titlebar +
        // custom SlabButtonStyle / Menu labels, AppKit treats control
        // mouseDowns as window drags, so Launch/Save/Stop/subnav/toolbar
        // appear dead. StatusBand uses an explicit drag handle instead.
        window.isMovableByWindowBackground = false
        window.titlebarAppearsTransparent = true
        window.backgroundColor = NSColor(srgbRed: 0.078, green: 0.098, blue: 0.161, alpha: 1.0)
        Self.fitWindowToVisibleScreen(window)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        AgentNeedsYou.shared.start(observing: model)
        for window in NSApp.windows {
            configureAndFitWindow(window)
        }
        let nc = NotificationCenter.default
        windowObservers.append(
            nc.addObserver(
                forName: NSWindow.didBecomeMainNotification,
                object: nil,
                queue: .main
            ) { [weak self] note in
                guard let win = note.object as? NSWindow else { return }
                MainActor.assumeIsolated {
                    self?.configureAndFitWindow(win)
                }
            }
        )
        windowObservers.append(
            nc.addObserver(
                forName: NSApplication.didChangeScreenParametersNotification,
                object: nil,
                queue: .main
            ) { _ in
                MainActor.assumeIsolated {
                    for window in NSApp.windows {
                        AppDelegate.fitWindowToVisibleScreen(window)
                    }
                }
            }
        )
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
