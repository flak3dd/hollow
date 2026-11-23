//
//  BrowserUseClient.swift
//  Hollow
//
//  Integration client for Browser Use Cloud API V4.
//
//  Browser Use Cloud is an autonomous browser automation platform.
//  API Reference: https://docs.browser-use.com/cloud/api-v4-overview
//  - Base URL: https://api.browser-use.com/api/v4
//  - Header: X-Browser-Use-API-Key: <key>
//

import Foundation
import Security

/// Stores the Browser Use Cloud API key in the user's macOS Keychain instead of
/// plaintext JSON on disk.
enum BrowserUseKeychain {
    private static let service = "dev.hollow.app.browser-use"
    private static let account = "api-key"

    static func load() -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        guard status == errSecSuccess, let data = result as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    @discardableResult
    static func save(_ key: String) -> Bool {
        let trimmed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            delete()
            return true
        }
        guard let data = trimmed.data(using: .utf8) else { return false }
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        let attributes: [String: Any] = [
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        ]
        let updateStatus = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
        if updateStatus == errSecSuccess {
            return true
        }
        var addQuery = query
        addQuery[kSecValueData as String] = data
        addQuery[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        return SecItemAdd(addQuery as CFDictionary, nil) == errSecSuccess
    }

    static func delete() {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        SecItemDelete(query as CFDictionary)
    }
}

/// Supported model tiers on Browser Use Cloud API V4.
enum BrowserUseModelTier: String, CaseIterable, Codable, Identifiable, Sendable {
    case auto = "auto"
    case gptLuna = "gpt-5.6-luna"
    case grok45 = "grok-4.5"
    case grok46 = "grok-4.6"
    case claudeSonnet = "claude-sonnet-5"
    case claudeOpus = "claude-opus-5"
    case deepseek = "deepseek-v4-flash-vision"
    case glmFlash = "glm-5.3-flash"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .auto: "Browser Use Cloud Auto (Recommended)"
        case .gptLuna: "GPT-5.6 Luna"
        case .grok45: "Grok 4.5"
        case .grok46: "Grok 4.6"
        case .claudeSonnet: "Claude Sonnet 5"
        case .claudeOpus: "Claude Opus 5"
        case .deepseek: "DeepSeek V4 Flash Vision"
        case .glmFlash: "GLM 5.3 Flash"
        }
    }

    var badge: String {
        switch self {
        case .auto: "AUTO"
        case .gptLuna: "LUNA"
        case .grok45, .grok46: "GROK"
        case .claudeSonnet, .claudeOpus: "CLAUDE"
        case .deepseek: "DEEPSEEK"
        case .glmFlash: "GLM"
        }
    }

    var description: String {
        switch self {
        case .auto: "Platform-optimized model automatically managed by Browser Use Cloud."
        case .gptLuna: "Fast, balanced general web navigation model."
        case .grok45: "Grok 4.5 high-throughput reasoning model."
        case .grok46: "Grok 4.6 frontier reasoning model."
        case .claudeSonnet: "Advanced vision and multi-step tool execution."
        case .claudeOpus: "Maximum reasoning depth for complex web workflows."
        case .deepseek: "Rapid visual DOM parsing and element interaction."
        case .glmFlash: "Low-latency lightweight browser model."
        }
    }
}

/// A Browser Use Cloud V4 run record.
struct BrowserUseRun: Codable, Identifiable, Sendable {
    let id: String
    var status: String
    var task: String?
    var model: String?
    var result: String?
    var error: String?
    var sessionId: String?
    var createdAt: String?

    enum CodingKeys: String, CodingKey {
        case id
        case runId = "run_id"
        case status
        case task
        case model
        case result
        case error
        case sessionId = "sessionId"
        case sessionIdSnake = "session_id"
        case createdAt = "createdAt"
        case createdAtSnake = "created_at"
    }

    init(
        id: String,
        status: String = "queued",
        task: String? = nil,
        model: String? = nil,
        result: String? = nil,
        error: String? = nil,
        sessionId: String? = nil,
        createdAt: String? = nil
    ) {
        self.id = id
        self.status = status
        self.task = task
        self.model = model
        self.result = result
        self.error = error
        self.sessionId = sessionId
        self.createdAt = createdAt
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        if let idVal = try? container.decode(String.self, forKey: .id) {
            self.id = idVal
        } else if let runIdVal = try? container.decode(String.self, forKey: .runId) {
            self.id = runIdVal
        } else {
            self.id = UUID().uuidString
        }

        self.status = (try? container.decode(String.self, forKey: .status)) ?? "queued"
        self.task = try? container.decodeIfPresent(String.self, forKey: .task)
        self.model = try? container.decodeIfPresent(String.self, forKey: .model)
        self.result = try? container.decodeIfPresent(String.self, forKey: .result)
        self.error = try? container.decodeIfPresent(String.self, forKey: .error)
        self.sessionId = (try? container.decodeIfPresent(String.self, forKey: .sessionId))
            ?? (try? container.decodeIfPresent(String.self, forKey: .sessionIdSnake))
        self.createdAt = (try? container.decodeIfPresent(String.self, forKey: .createdAt))
            ?? (try? container.decodeIfPresent(String.self, forKey: .createdAtSnake))
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(id, forKey: .id)
        try container.encode(status, forKey: .status)
        try container.encodeIfPresent(task, forKey: .task)
        try container.encodeIfPresent(model, forKey: .model)
        try container.encodeIfPresent(result, forKey: .result)
        try container.encodeIfPresent(error, forKey: .error)
        try container.encodeIfPresent(sessionId, forKey: .sessionId)
        try container.encodeIfPresent(createdAt, forKey: .createdAt)
    }

    var isRunning: Bool {
        let s = status.lowercased()
        return s == "running" || s == "pending" || s == "started" || s == "queued" || s == "created"
    }

    var isCompleted: Bool {
        let s = status.lowercased()
        return s == "completed" || s == "finished" || s == "success"
    }

    var isFailed: Bool {
        let s = status.lowercased()
        return s == "failed" || s == "error" || s == "stopped" || s == "cancelled"
    }
}

/// Stored settings for Browser Use Cloud.
struct BrowserUseConfig: Codable, Sendable {
    var apiKey: String = ""
    var selectedModel: BrowserUseModelTier = .auto
    var targetProfileId: String? = nil
    var customCdpUrl: String = ""

    enum CodingKeys: String, CodingKey {
        case apiKey
        case selectedModel
        case targetProfileId
        case customCdpUrl
    }

    init(
        apiKey: String = "",
        selectedModel: BrowserUseModelTier = .auto,
        targetProfileId: String? = nil,
        customCdpUrl: String = ""
    ) {
        self.apiKey = apiKey
        self.selectedModel = selectedModel
        self.targetProfileId = targetProfileId
        self.customCdpUrl = customCdpUrl
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.apiKey = (try? container.decode(String.self, forKey: .apiKey)) ?? ""
        if let model = try? container.decode(BrowserUseModelTier.self, forKey: .selectedModel) {
            self.selectedModel = model
        } else {
            // Graceful fallback for previously stored invalid strings (e.g. "bu-ultra")
            self.selectedModel = .auto
        }
        self.targetProfileId = try? container.decodeIfPresent(String.self, forKey: .targetProfileId)
        self.customCdpUrl = (try? container.decode(String.self, forKey: .customCdpUrl)) ?? ""
    }
}

/// Lightweight Sendable HTTP client for Browser Use Cloud API V4.
struct BrowserUseClient: Sendable {
    let apiKey: String
    private let baseURL = URL(string: "https://api.browser-use.com/api/v4")!

    private static let sharedSession: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 300
        return URLSession(configuration: config)
    }()

    private var session: URLSession { Self.sharedSession }

    private var decoder: JSONDecoder {
        let d = JSONDecoder()
        return d
    }

    init(apiKey: String) {
        self.apiKey = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Dispatches a new task run using API V4.
    func createRun(task: String, model: String? = nil) async throws -> BrowserUseRun {
        let trimmedKey = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedKey.isEmpty else {
            throw NSError(
                domain: "BrowserUse",
                code: 401,
                userInfo: [NSLocalizedDescriptionKey: "Browser Use API key is required. Add your key at cloud.browser-use.com/settings."]
            )
        }

        let url = baseURL.appendingPathComponent("runs")
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.setValue(trimmedKey, forHTTPHeaderField: "X-Browser-Use-API-Key")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")

        var payload: [String: Any] = [
            "task": task.trimmingCharacters(in: .whitespacesAndNewlines)
        ]
        // Only include model if a specific non-auto model is explicitly selected
        if let m = model, !m.isEmpty && m.lowercased() != "auto" && m.lowercased() != "default" {
            payload["model"] = m
        }

        request.httpBody = try JSONSerialization.data(withJSONObject: payload)

        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse else {
            throw NSError(domain: "BrowserUse", code: 0, userInfo: [NSLocalizedDescriptionKey: "Invalid network response from Browser Use Cloud."])
        }

        guard (200..<300).contains(http.statusCode) else {
            let msg = Self.parseErrorMessage(data: data, statusCode: http.statusCode)
            throw NSError(domain: "BrowserUse", code: http.statusCode, userInfo: [NSLocalizedDescriptionKey: msg])
        }

        do {
            return try decoder.decode(BrowserUseRun.self, from: data)
        } catch {
            if let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
               let runId = json["id"] as? String ?? json["run_id"] as? String {
                return BrowserUseRun(
                    id: runId,
                    status: json["status"] as? String ?? "queued",
                    task: json["task"] as? String ?? task,
                    model: json["model"] as? String,
                    result: json["result"] as? String,
                    error: json["error"] as? String,
                    sessionId: json["sessionId"] as? String ?? json["session_id"] as? String,
                    createdAt: json["createdAt"] as? String ?? json["created_at"] as? String
                )
            }
            throw NSError(domain: "BrowserUse", code: 0, userInfo: [NSLocalizedDescriptionKey: "Failed to parse run response: \(error.localizedDescription)"])
        }
    }

    /// Fetches status and result for an active run.
    func getRun(id: String) async throws -> BrowserUseRun {
        let url = baseURL.appendingPathComponent("runs").appendingPathComponent(id)
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue(apiKey, forHTTPHeaderField: "X-Browser-Use-API-Key")

        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse else {
            throw NSError(domain: "BrowserUse", code: 0, userInfo: [NSLocalizedDescriptionKey: "Invalid network response."])
        }

        guard (200..<300).contains(http.statusCode) else {
            let msg = Self.parseErrorMessage(data: data, statusCode: http.statusCode)
            throw NSError(domain: "BrowserUse", code: http.statusCode, userInfo: [NSLocalizedDescriptionKey: msg])
        }

        do {
            return try decoder.decode(BrowserUseRun.self, from: data)
        } catch {
            if let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
               let runId = json["id"] as? String ?? json["run_id"] as? String {
                return BrowserUseRun(
                    id: runId,
                    status: json["status"] as? String ?? "unknown",
                    task: json["task"] as? String,
                    model: json["model"] as? String,
                    result: json["result"] as? String,
                    error: json["error"] as? String,
                    sessionId: json["sessionId"] as? String ?? json["session_id"] as? String,
                    createdAt: json["createdAt"] as? String ?? json["created_at"] as? String
                )
            }
            throw NSError(domain: "BrowserUse", code: 0, userInfo: [NSLocalizedDescriptionKey: "Failed to parse run status: \(error.localizedDescription)"])
        }
    }

    /// Cancels an in-flight run and verifies the HTTP status returned by the API.
    func cancelRun(id: String) async throws {
        let url = baseURL.appendingPathComponent("runs").appendingPathComponent(id).appendingPathComponent("cancel")
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.setValue(apiKey, forHTTPHeaderField: "X-Browser-Use-API-Key")

        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse else {
            throw NSError(domain: "BrowserUse", code: 0, userInfo: [NSLocalizedDescriptionKey: "Invalid network response while cancelling run."])
        }
        guard (200..<300).contains(http.statusCode) else {
            let msg = Self.parseErrorMessage(data: data, statusCode: http.statusCode)
            throw NSError(domain: "BrowserUse", code: http.statusCode, userInfo: [NSLocalizedDescriptionKey: msg])
        }
    }

    /// Extracts clean, readable error messages from Browser Use Cloud responses.
    private static func parseErrorMessage(data: Data, statusCode: Int) -> String {
        if let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            if let detail = json["detail"] {
                if let str = detail as? String { return str }
                if let arr = detail as? [[String: Any]] {
                    let msgs = arr.compactMap { $0["msg"] as? String ?? $0["message"] as? String }
                    if !msgs.isEmpty { return msgs.joined(separator: "; ") }
                }
                return String(describing: detail)
            }
            if let message = json["message"] as? String { return message }
            if let error = json["error"] as? String { return error }
            if let errObj = json["error"] as? [String: Any], let msg = errObj["message"] as? String {
                return msg
            }
        }
        if let text = String(data: data, encoding: .utf8), !text.isEmpty {
            let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty { return trimmed }
        }
        if statusCode == 401 {
            return "Unauthorized (401). Invalid Browser Use API key. Generate an API key at cloud.browser-use.com/settings."
        }
        if statusCode == 404 {
            return "Run or resource not found (404)."
        }
        return "HTTP error \(statusCode)"
    }
}
