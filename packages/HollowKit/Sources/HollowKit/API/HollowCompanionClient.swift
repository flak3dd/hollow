//
//  HollowCompanionClient.swift
//  HollowKit
//
//  Cross-platform async REST & SSE client speaking to a paired Hollow host.
//

import Foundation

public enum HollowCompanionError: LocalizedError, Sendable {
    case server(status: Int, message: String)
    case transport(String)

    public var errorDescription: String? {
        switch self {
        case let .server(status, message):
            "Server (\(status)): \(message)"
        case let .transport(detail):
            detail
        }
    }
}

private struct ServerErrorEnvelope: Decodable {
    let error: String?
    let message: String?
}

public struct HollowCompanionClient: Sendable {
    public let baseURL: URL
    public let token: String
    public let certSha256: String?

    private let decoder: JSONDecoder = HollowWireCoding.makeDecoder()
    private let encoder: JSONEncoder = HollowWireCoding.makeEncoder()

    public init(baseURL: URL, token: String, certSha256: String? = nil) {
        self.baseURL = baseURL
        self.token = token
        self.certSha256 = certSha256
    }

    private func makeSession(timeout: TimeInterval = 20) -> URLSession {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = timeout
        config.timeoutIntervalForResource = max(timeout * 2, 60)
        config.waitsForConnectivity = false
        if let certSha256, !certSha256.isEmpty {
            return URLSession(
                configuration: config,
                delegate: PinnedHostSessionDelegate(expectedSha256Hex: certSha256),
                delegateQueue: nil
            )
        }
        return URLSession(configuration: config)
    }

    // MARK: - Core Fleet Operations

    public func health() async throws {
        _ = try await raw(path: "/healthz", method: "GET")
    }

    public func listProfiles() async throws -> [HollowProfile] {
        try await send(path: "/profiles", method: "GET")
    }

    public func listRunning() async throws -> [String: Int] {
        try await send(path: "/running", method: "GET")
    }

    public func listProxies() async throws -> [HollowProxy] {
        try await send(path: "/proxies", method: "GET")
    }

    public func launchProfile(id: String) async throws {
        _ = try await raw(path: "/profiles/\(id)/launch", method: "POST", timeout: 90)
    }

    public func stopProfile(id: String) async throws {
        _ = try await raw(path: "/profiles/\(id)/stop", method: "POST", timeout: 30)
    }

    public func coherence(profileId: String) async throws -> HollowCoherenceReport {
        try await send(path: "/profiles/\(profileId)/coherence", method: "GET", timeout: 30)
    }

    public func autoFixCoherence(profileId: String) async throws -> HollowCoherenceFixResult {
        try await send(path: "/profiles/\(profileId)/coherence/fix", method: "POST", timeout: 45)
    }

    // MARK: - Agent Cockpit & Live Steer

    public func listTasks() async throws -> [HollowAgentTask] {
        try await send(path: "/tasks", method: "GET")
    }

    public func startTask(profileId: String, spec: HollowAgentTaskSpec) async throws -> HollowAgentTask {
        try await send(
            path: "/profiles/\(profileId)/task",
            method: "POST",
            body: try encoder.encode(spec),
            timeout: 30
        )
    }

    public func nudgeTask(taskId: String, message: String) async throws -> HollowAgentTask {
        struct Body: Encodable { let message: String }
        return try await send(
            path: "/tasks/\(taskId)/nudge",
            method: "POST",
            body: try encoder.encode(Body(message: message))
        )
    }

    public func yieldTask(taskId: String, reason: String? = nil) async throws -> HollowAgentTask {
        struct Body: Encodable { let reason: String? }
        return try await send(
            path: "/tasks/\(taskId)/yield",
            method: "POST",
            body: try encoder.encode(Body(reason: reason))
        )
    }

    public func resumeTask(taskId: String, operatorNote: String? = nil) async throws -> HollowAgentTask {
        struct Body: Encodable { let operatorNote: String? }
        return try await send(
            path: "/tasks/\(taskId)/resume",
            method: "POST",
            body: try encoder.encode(Body(operatorNote: operatorNote))
        )
    }

    public func cancelTask(taskId: String) async throws {
        _ = try await raw(path: "/tasks/\(taskId)/cancel", method: "POST")
    }

    public func listBatches() async throws -> [HollowBatchSummary] {
        try await send(path: "/batches", method: "GET")
    }

    public func listVaultSecrets() async throws -> [HollowVaultSecretSummary] {
        try await send(path: "/vault/secrets", method: "GET")
    }

    // MARK: - Companion Viewport Takeover

    public func viewportFrame(profileId: String) async throws -> HollowViewportFrame {
        try await send(path: "/profiles/\(profileId)/viewport/frame", method: "GET", timeout: 25)
    }

    // MARK: - Live Agent SSE Stream

    public func streamAgentEvents() -> AsyncThrowingStream<HollowAgentSSEEvent, Error> {
        let url = endpointURL("/agent/events")
        let token = self.token
        let certSha256 = self.certSha256

        return AsyncThrowingStream { continuation in
            let task = Task {
                let config = URLSessionConfiguration.ephemeral
                config.timeoutIntervalForRequest = 300
                config.timeoutIntervalForResource = 86_400
                let session: URLSession = if let certSha256, !certSha256.isEmpty {
                    URLSession(
                        configuration: config,
                        delegate: PinnedHostSessionDelegate(expectedSha256Hex: certSha256),
                        delegateQueue: nil
                    )
                } else {
                    URLSession(configuration: config)
                }
                defer { session.invalidateAndCancel() }

                var request = URLRequest(url: url)
                // Cloudflare Quick Tunnels (`*.trycloudflare.com`) can buffer GET
                // streaming responses at the edge; POST flushes SSE chunks in real time.
                let isQuickTunnel = url.host?.lowercased().hasSuffix(".trycloudflare.com") == true
                request.httpMethod = isQuickTunnel ? "POST" : "GET"
                request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
                request.setValue("text/event-stream", forHTTPHeaderField: "Accept")
                request.setValue("no-cache", forHTTPHeaderField: "Cache-Control")

                let decoder = HollowWireCoding.makeDecoder()
                do {
                    let (bytes, response) = try await session.bytes(for: request)
                    guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                        let code = (response as? HTTPURLResponse)?.statusCode ?? 0
                        continuation.finish(throwing: HollowCompanionError.server(status: code, message: "SSE connection rejected"))
                        return
                    }
                    var dataLines: [String] = []
                    for try await line in bytes.lines {
                        if Task.isCancelled { break }
                        if line.hasPrefix("data:") {
                            let payload = String(line.dropFirst(5)).trimmingCharacters(in: .whitespaces)
                            dataLines.append(payload)
                        } else if line.isEmpty, !dataLines.isEmpty {
                            let joined = dataLines.joined(separator: "\n")
                            dataLines.removeAll(keepingCapacity: true)
                            if let json = joined.data(using: .utf8),
                               let event = try? decoder.decode(HollowAgentSSEEvent.self, from: json) {
                                continuation.yield(event)
                            }
                        }
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in
                task.cancel()
            }
        }
    }

    // MARK: - Transport Helpers

    // MARK: - Blind-Handle Encrypted Autofill Vault

    public func listAutofillPresets() async throws -> [HollowAutofillPreset] {
        try await send(path: "/autofill/presets", method: "GET")
    }

    public func listPendingFillApprovals() async throws -> [HollowPendingFillApproval] {
        try await send(path: "/autofill/approvals", method: "GET")
    }

    public func approveFill(
        approvalId: String,
        body: HollowApproveFillRequest
    ) async throws -> HollowExecuteFillResult {
        try await send(
            path: "/autofill/approvals/\(approvalId)/approve",
            method: "POST",
            body: try encoder.encode(body)
        )
    }

    public func rejectFill(
        approvalId: String,
        body: HollowRejectFillRequest = HollowRejectFillRequest()
    ) async throws -> HollowAutofillReceipt {
        try await send(
            path: "/autofill/approvals/\(approvalId)/reject",
            method: "POST",
            body: try encoder.encode(body)
        )
    }

    public func listAutofillReceipts(limit: Int = 25) async throws -> [HollowAutofillReceipt] {
        try await send(path: "/autofill/receipts?limit=\(limit)", method: "GET")
    }

    private func send<T: Decodable>(
        path: String,
        method: String,
        body: Data? = nil,
        timeout: TimeInterval = 20
    ) async throws -> T {
        let data = try await raw(path: path, method: method, body: body, timeout: timeout)
        do {
            return try decoder.decode(T.self, from: data)
        } catch {
            throw HollowCompanionError.transport("Could not decode response: \(error.localizedDescription)")
        }
    }

    /// Safely joins a relative API path onto `baseURL` without producing double
    /// slashes on standard HTTPS tunnel origins (e.g. `https://slug.trycloudflare.com`).
    public func endpointURL(_ path: String) -> URL {
        let trimmedBase = baseURL.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let normalizedPath = path.hasPrefix("/") ? path : "/\(path)"
        return URL(string: trimmedBase + normalizedPath) ?? baseURL.appending(path: normalizedPath)
    }

    private func raw(
        path: String,
        method: String,
        body: Data? = nil,
        timeout: TimeInterval = 20
    ) async throws -> Data {
        let url = endpointURL(path)
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        if let body {
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }

        let session = makeSession(timeout: timeout)
        defer { session.invalidateAndCancel() }

        let responseData: Data
        let response: URLResponse
        do {
            (responseData, response) = try await session.data(for: request)
        } catch {
            throw HollowCompanionError.transport(error.localizedDescription)
        }

        guard let http = response as? HTTPURLResponse else {
            throw HollowCompanionError.transport("Invalid HTTP response")
        }
        guard (200..<300).contains(http.statusCode) else {
            let env = try? decoder.decode(ServerErrorEnvelope.self, from: responseData)
            let msg = env?.message ?? env?.error ?? HTTPURLResponse.localizedString(forStatusCode: http.statusCode)
            throw HollowCompanionError.server(status: http.statusCode, message: msg)
        }
        return responseData
    }
}
