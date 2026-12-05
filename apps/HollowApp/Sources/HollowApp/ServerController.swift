//
//  ServerController.swift
//  Hollow
//
//  Owns the `hollow-api` child process for the lifetime of the app.
//
//  Three things here are load-bearing and easy to get wrong:
//
//  * The child is started as a real `Process`, not `nohup`. A detached server
//    outlives the app that owns it, and then two instances fight over the same
//    SQLite file.
//  * Shutdown sends **SIGINT**, not SIGTERM. The server's only shutdown path is
//    `tokio::signal::ctrl_c()`, which on Unix means SIGINT; a SIGTERM would
//    kill it outright, mid-write.
//  * Browsers are stopped *before* the server goes away. The server has no
//    `Drop` that reaps Chrome, so terminating it first would strand a browser
//    per running profile, still running the logged-in session, with no parent.
//    `AppModel` stops the profiles; this type only has to make sure the server
//    is really gone afterwards.
//

import AppKit
import Darwin
import Foundation
import Observation

enum ServerState: Equatable {
    case stopped
    case starting
    case running(port: Int)
    case failed(String)

    var isRunning: Bool { if case .running = self { true } else { false } }
    var isStarting: Bool { if case .starting = self { true } else { false } }
}

/// A log sink that pipe readers can write to from any thread.
///
/// The server writes to a pipe, so reads arrive on a Foundation queue rather
/// than the main actor. This is the narrow, explicitly-unchecked seam that lets
/// those threads append without hopping actors on every line.
///
/// Lines are also appended to a file, because the usual time to need this log
/// is *after* a failed launch, and an in-memory buffer is gone by then.
final class LogBox: @unchecked Sendable {
    private let lock = NSLock()
    private var storage: [String] = []
    private let limit = 500
    private let fileURL: URL?
    private let fileHandle: FileHandle?

    init(fileURL: URL?) {
        self.fileURL = fileURL
        guard let fileURL else {
            self.fileHandle = nil
            return
        }
        // Truncate, so each run starts from a clean slate and a stale file
        // never gets mistaken for this launch's output.
        FileManager.default.createFile(atPath: fileURL.path, contents: nil)
        self.fileHandle = try? FileHandle(forWritingTo: fileURL)
    }

    deinit {
        try? fileHandle?.close()
    }

    func append(_ line: String) {
        lock.lock()
        defer { lock.unlock() }
        storage.append(line)
        if storage.count > limit {
            storage.removeFirst(storage.count - limit)
        }
        if let fileHandle {
            try? fileHandle.write(contentsOf: Data((line + "\n").utf8))
        }
    }

    func clear() {
        lock.lock()
        defer { lock.unlock() }
        storage.removeAll()
        if let fileHandle {
            // Re-open, which is the only way to get a truncated file without
            // holding the descriptor the server is still writing to.
            try? fileHandle.truncate(atOffset: 0)
        }
    }

    var location: URL? { fileURL }

    func drain() -> [String] {
        lock.lock()
        defer { lock.unlock() }
        return storage
    }
}

@MainActor
@Observable
final class ServerController {
    private(set) var state: ServerState = .stopped
    private(set) var logBox = LogBox(fileURL: nil)

    /// Debug ports of browsers this app launched. Kept so shutdown can reap a
    /// browser that outlived the server.
    private(set) var browserPorts: Set<Int> = []

    /// Invoked on the main actor when a previously ready server exits on its own.
    var onUnexpectedExit: ((String) -> Void)?

    private var process: Process?
    private var pipes: [Pipe] = []
    private var client: APIClient?
    private(set) var tunnelStatus: APIClient.TunnelStatus?

    func pairCompanionDevice(
        deviceName: String,
        baseUrl: String? = nil,
        hostName: String? = nil,
        scopes: [String]? = nil,
        includeMailboxGrant: Bool = false
    ) async throws -> APIClient.CompanionPairResponse {
        guard let client else {
            throw HollowAPIError.transport("Start the local Hollow server first.")
        }
        return try await client.pairCompanionDevice(
            deviceName: deviceName,
            baseUrl: baseUrl,
            hostName: hostName,
            scopes: scopes,
            includeMailboxGrant: includeMailboxGrant
        )
    }

    @discardableResult
    func refreshTunnelStatus() async -> APIClient.TunnelStatus? {
        guard let client, state.isRunning else {
            tunnelStatus = nil
            return nil
        }
        if let status = try? await client.getTunnelStatus() {
            tunnelStatus = status
            return status
        }
        return tunnelStatus
    }

    func startTunnel(
        provider: String = "cloudflared_quick",
        publicUrl: String? = nil,
        tunnelToken: String? = nil
    ) async throws -> APIClient.TunnelStatus {
        guard let client else {
            throw HollowAPIError.transport("Start the local Hollow server first.")
        }
        let status = try await client.startTunnel(
            provider: provider,
            publicUrl: publicUrl,
            tunnelToken: tunnelToken
        )
        tunnelStatus = status
        return status
    }

    func stopTunnel() async throws -> APIClient.TunnelStatus {
        guard let client else {
            tunnelStatus = nil
            throw HollowAPIError.transport("Start the local Hollow server first.")
        }
        let status = try await client.stopTunnel()
        tunnelStatus = status
        return status
    }
    private var port: Int = 0
    private var startGeneration: UInt64 = 0
    private var stopping = false

    // MARK: - Paths

    /// Where profiles, keys, the token and engines live.
    let dataRoot: URL

    /// A binary to use instead of the one `resolveServerBinary()` finds.
    ///
    /// Tests set it to a stub that fails, or that serves `/healthz` once and
    /// then exits, because a real `hollow-api` cannot be made to do either on
    /// cue. The app leaves it `nil` and gets the bundled binary.
    private let binaryOverride: URL?

    init(dataRoot: URL? = nil, binaryOverride: URL? = nil) {
        self.dataRoot = dataRoot ?? Self.defaultDataRoot()
        self.binaryOverride = binaryOverride
    }

    #if DEBUG
    func seedRunningForPreview(port: Int = 8787) {
        self.state = .running(port: port)
    }
    #endif

    nonisolated static func defaultDataRoot() -> URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(filePath: NSHomeDirectory()).appending(path: "Library/Application Support")
        return base.appending(path: "Hollow")
    }

    private var tokenURL: URL { dataRoot.appending(path: "api.token") }

    /// The server binary, preferring an explicit override, then the copy inside
    /// the app bundle, then a debug build in the checkout.
    nonisolated static func resolveServerBinary() -> URL? {
        let fm = FileManager.default
        if let override = ProcessInfo.processInfo.environment["HOLLOW_API_BIN"] {
            let url = URL(filePath: override)
            if fm.isExecutableFile(atPath: url.path) { return url }
        }
        if let bundled = Bundle.main.url(forResource: "hollow-api", withExtension: nil),
           fm.isExecutableFile(atPath: bundled.path) {
            return bundled
        }
        // `#filePath` is .../apps/HollowApp/Sources/HollowApp/ServerController.swift
        // 5 deletions are required to reach the repository root:
        // 1: ServerController.swift, 2: HollowApp, 3: Sources, 4: HollowApp, 5: apps
        var checkoutRoot = URL(filePath: #filePath)
        for _ in 0..<5 {
            checkoutRoot = checkoutRoot.deletingLastPathComponent()
        }
        let cwd = URL(filePath: fm.currentDirectoryPath)
        let candidates = [
            checkoutRoot.appending(path: "target/debug/hollow-api"),
            checkoutRoot.appending(path: "target/release/hollow-api"),
            cwd.appending(path: "target/debug/hollow-api"),
            cwd.appending(path: "target/release/hollow-api"),
            cwd.appending(path: "../../target/debug/hollow-api"),
            cwd.appending(path: "../../target/release/hollow-api"),
            checkoutRoot.appending(path: "apps/HollowApp/build/Hollow.app/Contents/Resources/hollow-api"),
        ]
        for candidate in candidates {
            if fm.isExecutableFile(atPath: candidate.path) { return candidate }
        }
        return nil
    }

    /// Resolves the `hollow-mcp` stdio server binary for external MCP clients
    /// (Claude Desktop, Cursor, etc.). Falls back to a sibling `hollow-mcp`
    /// next to `resolveServerBinary()` when not yet compiled separately.
    nonisolated static func resolveMcpBinary() -> URL? {
        let fm = FileManager.default
        if let override = ProcessInfo.processInfo.environment["HOLLOW_MCP_BIN"] {
            let url = URL(filePath: override)
            if fm.isExecutableFile(atPath: url.path) { return url }
        }
        if let bundled = Bundle.main.url(forResource: "hollow-mcp", withExtension: nil),
           fm.isExecutableFile(atPath: bundled.path) {
            return bundled
        }
        var checkoutRoot = URL(filePath: #filePath)
        for _ in 0..<5 {
            checkoutRoot = checkoutRoot.deletingLastPathComponent()
        }
        let cwd = URL(filePath: fm.currentDirectoryPath)
        let candidates = [
            checkoutRoot.appending(path: "target/debug/hollow-mcp"),
            checkoutRoot.appending(path: "target/release/hollow-mcp"),
            cwd.appending(path: "target/debug/hollow-mcp"),
            cwd.appending(path: "target/release/hollow-mcp"),
            cwd.appending(path: "../../target/debug/hollow-mcp"),
            cwd.appending(path: "../../target/release/hollow-mcp"),
            checkoutRoot.appending(path: "apps/HollowApp/build/Hollow.app/Contents/Resources/hollow-mcp"),
        ]
        for candidate in candidates {
            if fm.isExecutableFile(atPath: candidate.path) { return candidate }
        }
        if let serverBin = resolveServerBinary() {
            return serverBin.deletingLastPathComponent().appending(path: "hollow-mcp")
        }
        return nil
    }

    /// Raises macOS LaunchServices' 256-FD soft limit (`RLIMIT_NOFILE`) before
    /// spawning `hollow-api`, so proxied Chrome profiles inherit enough file
    /// descriptors for concurrent web traffic even when Hollow.app is opened
    /// from Finder or Spotlight.
    @discardableResult
    nonisolated static func raiseOpenFileLimit() -> rlim_t {
        var limit = rlimit()
        guard getrlimit(RLIMIT_NOFILE, &limit) == 0 else { return 0 }
        let targets: [rlim_t] = [65_536, 10_240, 4_096]
        for wanted in targets {
            let cap = min(wanted, limit.rlim_max)
            if cap <= limit.rlim_cur {
                return limit.rlim_cur
            }
            var next = rlimit(rlim_cur: cap, rlim_max: limit.rlim_max)
            if setrlimit(RLIMIT_NOFILE, &next) == 0 {
                return cap
            }
        }
        return limit.rlim_cur
    }

    // MARK: - Lifecycle

    func start() async {
        Self.raiseOpenFileLimit()
        // `.failed` is a starting point, not a terminal one. It is where a
        // slow start, a stale port or a dead token leaves the controller, and
        // every surface that offers Start treats it as retryable
        // (`ServerView` disables Start only while running, and Restart only
        // while starting). Refusing here made Start a button that re-printed
        // the previous failure forever.
        guard !state.isRunning, !state.isStarting else { return }

        startGeneration &+= 1
        let gen = startGeneration
        stopping = false

        guard let binary = binaryOverride ?? Self.resolveServerBinary() else {
            state = .failed(
                "Could not find hollow-api. Build it with `cargo build -p hollow-api --bin hollow-api`, "
                    + "or set HOLLOW_API_BIN to its path."
            )
            return
        }

        state = .starting
        try? FileManager.default.createDirectory(at: dataRoot, withIntermediateDirectories: true)
        logBox = LogBox(fileURL: dataRoot.appending(path: "server.log"))
        logBox.append("— log opened \(logBox.location?.path ?? "in memory") —")

        let chosenPort = Self.freePort()
        let child = Process()
        child.executableURL = binary
        child.currentDirectoryURL = dataRoot

        var environment = ProcessInfo.processInfo.environment
        environment["HOLLOW_DATA_DIR"] = dataRoot.path
        environment["HOLLOW_API_PORT"] = String(chosenPort)
        environment["HOLLOW_NO_KEYCHAIN"] = environment["HOLLOW_NO_KEYCHAIN"] ?? "1"
        environment["RUST_LOG"] = environment["RUST_LOG"] ?? "info"
        child.environment = environment

        // Both streams are drained. A server whose stderr pipe fills up blocks
        // on the next write, which looks exactly like a hang.
        let box = logBox
        let attach: (Pipe) -> Void = { pipe in
            let handle = pipe.fileHandleForReading
            handle.readabilityHandler = { readable in
                let chunk = readable.availableData
                if chunk.isEmpty {
                    readable.readabilityHandler = nil
                    return
                }
                let text = String(decoding: chunk, as: UTF8.self)
                for line in text.split(separator: "\n", omittingEmptySubsequences: true) {
                    box.append(String(line))
                }
            }
        }
        let out = Pipe()
        let err = Pipe()
        child.standardOutput = out
        child.standardError = err
        attach(out)
        attach(err)
        pipes = [out, err]

        do {
            try child.run()
        } catch {
            shutdownChild()
            state = .failed("Could not start the server: \(error.localizedDescription)")
            return
        }
        process = child
        port = chosenPort
        logBox.append("— starting server on port \(chosenPort) —")

        // The child may have died on the spot (bad data root, engine missing).
        try? await Task.sleep(for: .milliseconds(150))
        guard startGeneration == gen else { return }
        if !child.isRunning {
            shutdownChild()
            state = .failed("The server exited immediately. See the log below.")
            return
        }

        let base = URL(string: "http://127.0.0.1:\(chosenPort)")!

        // The token is read before the readiness probe, not after, because the
        // server authenticates `/healthz` like every other route. On a first run
        // the file is created by the child, so this waits briefly for it to
        // appear rather than failing the whole start.
        let token = await waitForToken()
        guard startGeneration == gen else { return }
        guard let token else {
            shutdownChild()
            state = .failed("The server is running but its token file never appeared.")
            return
        }

        let probe = APIClient(baseURL: base, token: token)
        let healthy = await waitForHealth(probe)
        guard startGeneration == gen else { return }
        guard healthy else {
            let reason = child.isRunning ? "timed out" : "exited before becoming ready"
            shutdownChild()
            state = .failed("The server \(reason). See the log below.")
            return
        }

        client = APIClient(baseURL: base, token: token)
        state = .running(port: chosenPort)
        logBox.append("— server ready on port \(chosenPort) —")

        // A child that dies after it was ready leaves a UI that still looks
        // alive: `client` goes on pointing at the dead port, so every button
        // turns into a connection error with no reason attached to it. Watch
        // the exit and say what happened — and drop the client, so the first
        // click after a death reports the server rather than the socket.
        let exitLog = logBox
        child.terminationHandler = { [weak self] died in
            let status = died.terminationStatus
            Task { @MainActor in
                guard let self,
                      !self.stopping,
                      self.startGeneration == gen,
                      let current = self.process,
                      current === died,
                      self.state.isRunning
                else { return }
                self.shutdownChild()
                self.reapStrandedBrowsers()
                self.browserPorts.removeAll()
                let msg = "The server exited unexpectedly (status \(status)). Press Start to bring it back."
                exitLog.append("— server exited (status \(status)) —")
                self.state = .failed(msg)
                self.onUnexpectedExit?(msg)
            }
        }
    }

    func stop() async {
        stopping = true
        startGeneration &+= 1
        defer { stopping = false }
        guard let child = process else {
            shutdownChild()
            state = .stopped
            return
        }
        logBox.append("— stopping server —")

        // A deliberate stop is not a crash. The watchdog installed once the
        // server was ready is disarmed before the first signal, or it can race
        // and report `.failed` after `.stopped` has already been set.
        child.terminationHandler = nil

        // SIGINT, because that is the signal the server actually listens for.
        child.interrupt()
        let exited = await waitForExit(of: child, timeout: 5)
        if !exited {
            // It ignored the polite request; escalate rather than leave an
            // orphan holding the database.
            child.terminate()
            _ = await waitForExit(of: child, timeout: 2)
        }
        shutdownChild()
        reapStrandedBrowsers()
        browserPorts.removeAll()
        state = .stopped
    }

    /// Releases the child and its pipes.
    ///
    /// The readability handlers are cleared first: a pipe with a live handler
    /// keeps its file descriptor watched, so without this the app would spin
    /// forever on a child that is already gone.
    private func shutdownChild() {
        if let child = process {
            child.terminationHandler = nil
            if child.isRunning { child.interrupt() }
        }
        for pipe in pipes {
            pipe.fileHandleForReading.readabilityHandler = nil
        }
        pipes.removeAll()
        process = nil
        client = nil
        tunnelStatus = nil
    }

    // MARK: - Access

    /// The client, or `nil` when the server is not running. Views treat `nil`
    /// as "not ready" rather than as an error.
    var api: APIClient? { client }

    func noteBrowserLaunched(onDebugPort port: Int) {
        browserPorts.insert(port)
    }

    func noteBrowserStopped(onDebugPort port: Int) {
        browserPorts.remove(port)
    }

    /// Opens the HTML panel in the default browser using a single-use bootstrap
    /// nonce (`#bootstrap=<nonce>`). The fragment is not sent on `GET /`, is
    /// immediately cleared via `history.replaceState`, and exchanges once for an
    /// ephemeral session token.
    func openPanel() {
        guard case let .running(port) = state else { return }
        let apiClient = client
        Task { @MainActor in
            if let nonce = try? await apiClient?.bootstrapPanel(),
               !nonce.isEmpty,
               let url = URL(string: "http://127.0.0.1:\(port)/#bootstrap=\(nonce)") {
                NSWorkspace.shared.open(url)
            } else if let fallback = URL(string: "http://127.0.0.1:\(port)/") {
                NSWorkspace.shared.open(fallback)
            }
        }
    }

    func revealDataRoot() {
        NSWorkspace.shared.activateFileViewerSelecting([dataRoot])
    }

    // MARK: - Helpers

    private func readToken() -> String? {
        guard let text = try? String(contentsOf: tokenURL, encoding: .utf8) else { return nil }
        let token = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return token.isEmpty ? nil : token
    }

    /// Reads the token, allowing for a first run's file to appear.
    ///
    /// The same budget as [`waitForHealth`], deliberately: both wait for the
    /// same thing - a server that has not finished starting - and the token
    /// wait used to be a quarter of it. A slow start then failed here with
    /// "its token file never appeared" while the server was still coming up,
    /// which named the wrong problem and gave up four times too early.
    private func waitForToken() async -> String? {
        for _ in 0..<Self.readinessAttempts {
            if let token = readToken() { return token }
            if let child = process, !child.isRunning { return nil }
            try? await Task.sleep(for: .milliseconds(Self.readinessPollMilliseconds))
        }
        return nil
    }

    /// How many times, and how often, the app probes for a ready server.
    ///
    /// One budget for the token file and for `/healthz`, because they wait for
    /// the same thing. A server that has to give up on a keychain spends a
    /// second of it before it has written either file, and the two waits used
    /// to disagree about how long that was allowed to take.
    private static let readinessAttempts = 80
    private static let readinessPollMilliseconds = 150

    private func waitForHealth(_ probe: APIClient) async -> Bool {
        for _ in 0..<Self.readinessAttempts {  // ~12s at 150ms
            if let child = process, !child.isRunning { return false }
            if (try? await probe.health()) != nil { return true }
            try? await Task.sleep(for: .milliseconds(Self.readinessPollMilliseconds))
        }
        return false
    }

    /// Polls rather than awaiting `terminationHandler`, which is awkward to use
    /// exactly once from an async context.
    private func waitForExit(of child: Process, timeout: TimeInterval) async -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if !child.isRunning { return true }
            try? await Task.sleep(for: .milliseconds(50))
        }
        return !child.isRunning
    }

    /// Kills any browser still holding a debug port this app opened.
    ///
    /// Deliberately matched on the specific port rather than on any parentage:
    /// a session the user opened by other means is not this app's to reap.
    private func reapStrandedBrowsers() {
        let ports = browserPorts
        for port in ports {
            let pattern = "remote-debugging-port=\(port)"
            let process = Process()
            process.executableURL = URL(filePath: "/usr/bin/pkill")
            process.arguments = ["-f", pattern]
            process.standardOutput = Pipe()
            process.standardError = Pipe()
            try? process.run()
            process.waitUntilExit()
        }
    }

    /// Asks the kernel for an unused loopback port.
    ///
    /// A bind-then-close probe, so a relaunch after a crash does not fail on a
    /// port the previous process has not finished releasing.
    private static func freePort() -> Int {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { return 8787 }
        defer { close(fd) }

        var address = sockaddr_in()
        address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = 0
        address.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))

        let bound = withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockaddrPointer in
                bind(fd, sockaddrPointer, socklen_t(MemoryLayout<sockaddr_in>.size)) == 0
            }
        }
        guard bound else { return 8787 }

        var assigned = sockaddr_in()
        var length = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &assigned) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockaddrPointer in
                getsockname(fd, sockaddrPointer, &length)
            }
        }
        let port = Int(UInt16(bigEndian: assigned.sin_port))
        return port == 0 ? 8787 : port
    }
}
