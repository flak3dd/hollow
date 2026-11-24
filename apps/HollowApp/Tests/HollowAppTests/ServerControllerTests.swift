//
//  ServerControllerTests.swift
//  HollowAppTests
//
//  The two ways the window used to end up full of buttons that did nothing.
//
//  1. A start that failed could not be retried. `start()` accepted only
//     `.stopped` as an input, so once a slow or broken start left the
//     controller `.failed`, Start and Restart both re-played the old failure
//     and the app stayed inert until it was quit and reopened.
//  2. A server that died *after* it was ready was never noticed. `client` went
//     on pointing at the dead port and `state` stayed `.running`, so the status
//     band said online while every click became a connection error.
//
//  Both are exercised with a stub binary: a real `hollow-api` cannot be made to
//  die on cue.
//

import Foundation
import Testing

@testable import HollowApp

@Suite("Server controller")
@MainActor
struct ServerControllerTests {
    @Test("a failed start is retryable, not terminal")
    func startRetriesAfterAFailedStart() async {
        let root = Self.makeRoot()
        defer { try? FileManager.default.removeItem(at: root) }

        // Dies on its first run and serves on every run after it — one press of
        // Start too early, then a press that should work.
        let script = """
            import http.server, os, sys, threading, time
            root = os.environ["HOLLOW_DATA_DIR"]
            port = int(os.environ["HOLLOW_API_PORT"])
            marker = os.path.join(root, "first-attempt")
            if not os.path.exists(marker):
                with open(marker, "w") as f:
                    f.write("1")
                sys.exit(3)
            with open(os.path.join(root, "api.token"), "w") as f:
                f.write("stub-token")
            class Handler(http.server.BaseHTTPRequestHandler):
                def do_GET(self):
                    self.send_response(200)
                    self.send_header("Content-Length", "2")
                    self.end_headers()
                    self.wfile.write(b"ok")
                def log_message(self, *args):
                    pass
            server = http.server.HTTPServer(("127.0.0.1", port), Handler)
            threading.Thread(target=server.serve_forever, daemon=True).start()
            time.sleep(30)
            """
        let stub = Self.stub(in: root, name: "flaky", body: script, python: true)

        let controller = ServerController(dataRoot: root, binaryOverride: stub)
        await controller.start()
        guard case .failed = controller.state else {
            Issue.record("expected the first start to fail, got \(controller.state)")
            return
        }

        // The old guard returned here without spawning anything, leaving Start
        // to re-print the failure it had already shown.
        await controller.start()
        guard case .running = controller.state else {
            Issue.record("the retry did not reach running, got \(controller.state)")
            return
        }

        // A deliberate stop must not be reported as a crash: the watchdog is
        // disarmed before the signal.
        await controller.stop()
        #expect(controller.state == .stopped)
        try? await Task.sleep(for: .milliseconds(300))
        #expect(controller.state == .stopped, "a clean stop left \(controller.state)")
    }

    @Test("a server that exits after it was ready is reported, not shown as online")
    func serverExitingAfterReadyIsReported() async throws {
        let root = Self.makeRoot()
        defer { try? FileManager.default.removeItem(at: root) }

        // Serves /healthz long enough to be considered ready, then exits on its
        // own — the same shape as a crash a few seconds into a session.
        let script = """
            import http.server, os, threading, time
            root = os.environ["HOLLOW_DATA_DIR"]
            port = int(os.environ["HOLLOW_API_PORT"])
            with open(os.path.join(root, "api.token"), "w") as f:
                f.write("stub-token")
            class Handler(http.server.BaseHTTPRequestHandler):
                def do_GET(self):
                    self.send_response(200)
                    self.send_header("Content-Length", "2")
                    self.end_headers()
                    self.wfile.write(b"ok")
                def log_message(self, *args):
                    pass
            server = http.server.HTTPServer(("127.0.0.1", port), Handler)
            threading.Thread(target=server.serve_forever, daemon=True).start()
            # Long enough for start() to see it ready even when the whole suite
            # runs in parallel on a busy machine (1.5 s was sometimes too short).
            time.sleep(5)
            """
        let stub = Self.stub(in: root, name: "flaky", body: script, python: true)

        let controller = ServerController(dataRoot: root, binaryOverride: stub)
        await controller.start()
        guard case .running = controller.state else {
            Issue.record("expected the stub to reach running, got \(controller.state)")
            return
        }

        // The watchdog hops to the main actor, so poll rather than assume a
        // single tick is enough.
        let deadline = Date().addingTimeInterval(20)
        while Date() < deadline, controller.state.isRunning {
            try await Task.sleep(for: .milliseconds(100))
        }
        guard case let .failed(reason) = controller.state else {
            Issue.record("a dead server was left as \(controller.state)")
            return
        }
        #expect(reason.contains("exited"))
        #expect(controller.api == nil, "a dead server must not be handed out as a client")
    }

    // MARK: - Helpers

    private static func makeRoot() -> URL {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-server-tests-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        return root
    }

    private static func stub(in root: URL, name: String, body: String, python: Bool = false) -> URL {
        let url = root.appending(path: "\(name).sh")
        let shebang = python ? "#!/usr/bin/env python3\n" : ""
        try? (shebang + body).write(to: url, atomically: true, encoding: .utf8)
        try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: url.path)
        return url
    }
}
