//
//  APIClient.swift
//  Hollow
//
//  Typed wrapper over the loopback HTTP API.
//
//  Two conventions are worth stating, because they are the only reason the
//  decoding strategy is safe to use across the board:
//
//  1. The server speaks `snake_case` JSON, so both directions convert from and
//     to snake case. That keeps `CodingKeys` out of the model file.
//  2. Every call carries the bearer token. `/healthz` is not an exception:
//     the server's auth layer covers every route except the panel, so a probe
//     without a token is rejected, not answered.
//

import Foundation

enum HollowAPIError: LocalizedError, Sendable {
    /// The server answered, but with a non-success status.
    case server(status: Int, message: String)
    /// The server answered 409 with a remedy the client can perform itself:
    /// which proxy's stored password no longer opens. Carries the id (to open
    /// the right editor) and the name (to label the button).
    case proxyCredential(status: Int, message: String, proxyId: String, proxyName: String)
    /// The server did not answer at all.
    case transport(String)

    var errorDescription: String? {
        switch self {
        case let .server(_, message):
            message
        case let .proxyCredential(_, message, _, _):
            message
        case let .transport(detail):
            detail
        }
    }

    /// True when the failure is a conflict the user can clear themselves, which
    /// the UI shows differently from a hard fault.
    var isConflict: Bool {
        switch self {
        case let .server(status, _): return status == 409
        case .proxyCredential: return true
        case .transport: return false
        }
    }

    /// Maps a non-success status plus its decoded body (when there was one)
    /// onto the typed cases.
    ///
    /// This is the single mapping `raw()` uses, and it is the one place that
    /// knows the structured 409 exists: `code == "proxy_credential_unlock"`
    /// becomes `.proxyCredential` carrying which editor to open, everything
    /// else — including a body without the additive keys, from an older
    /// server — stays `.server` exactly as before.
    static func from(status: Int, body: ServerErrorBody?) -> HollowAPIError {
        guard let body else {
            return .server(
                status: status,
                message: HTTPURLResponse.localizedString(forStatusCode: status)
            )
        }
        let displayMessage: String
        if let msg = body.message, !msg.isEmpty {
            displayMessage = msg
        } else {
            displayMessage = body.error
        }
        if body.code == "proxy_credential_unlock",
           let proxyId = body.subjectId, !proxyId.isEmpty {
            return .proxyCredential(
                status: status,
                message: displayMessage,
                proxyId: proxyId,
                proxyName: body.subjectName ?? proxyId
            )
        }
        return .server(status: status, message: displayMessage)
    }
}

struct APIClient: Sendable {
    let baseURL: URL
    let token: String

    /// Short budget for ordinary CRUD / health probes.
    private static let session: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 15
        config.timeoutIntervalForResource = 30
        config.waitsForConnectivity = false
        return URLSession(configuration: config)
    }()

    /// Dedicated long-lived session for SSE event streams (`GET /agent/events`).
    private static let sseSession: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 300
        config.timeoutIntervalForResource = 86_400
        config.waitsForConnectivity = false
        return URLSession(configuration: config)
    }()

    /// Chrome launch/stop can take well over 10s while the engine starts.
    private static let longSession: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 120
        config.timeoutIntervalForResource = 180
        config.waitsForConnectivity = false
        return URLSession(configuration: config)
    }()

    private let decoder: JSONDecoder = HollowWireCoding.makeDecoder()

    private let encoder: JSONEncoder = HollowWireCoding.makeEncoder()

    // MARK: - Lifecycle

    /// Probes readiness.
    ///
    /// Authenticated like everything else except the panel: the server's auth
    /// layer covers every route, and assuming otherwise produces a probe that
    /// is rejected forever.
    func health() async throws {
        _ = try await raw(path: "/healthz", method: "GET", body: nil)
    }

    private struct PanelBootstrapResponse: Decodable, Sendable {
        let nonce: String
    }

    /// Mints a single-use, short-lived bootstrap nonce (`POST /panel/bootstrap`)
    /// so `openPanel()` unlocks the web panel without placing `api.token` into
    /// any HTTP response or URL history.
    func bootstrapPanel() async throws -> String {
        let res: PanelBootstrapResponse = try await send(
            path: "/panel/bootstrap",
            method: "POST",
            body: Optional<Data>.none
        )
        return res.nonce
    }

    struct CompanionPairResponse: Decodable, Sendable {
        let v: Int
        let tokenId: String
        let token: String
        let deviceName: String
        let baseUrl: String
        let hostName: String
        let nodeId: String?
        let nodeName: String?
        let role: String?
        let grantedScopes: [String]?
        let certSha256: String?
        let pairingUri: String
        let expiresAt: String?
        let tunnelActive: Bool?
    }

    struct TunnelProviderInfo: Decodable, Sendable, Identifiable, Equatable {
        let id: String
        let label: String
        let available: Bool
        let requiresUrl: Bool
        let requiresToken: Bool
        let detail: String
    }

    struct TunnelStatus: Decodable, Sendable, Equatable {
        let active: Bool
        let provider: String?
        let publicUrl: String?
        let host: String?
        let localPort: Int
        let startedAt: String?
        let pid: Int?
        let lastError: String?
        let availableProviders: [TunnelProviderInfo]
    }

    /// Mints a least-privilege `hlw_tok_` companion token (`POST /companion/pair`)
    /// and returns a QR-ready `hollow://pair?...` URI for Hollow iOS / iPadOS.
    func pairCompanionDevice(
        deviceName: String,
        baseUrl: String? = nil,
        hostName: String? = nil,
        scopes: [String]? = nil,
        includeMailboxGrant: Bool = false
    ) async throws -> CompanionPairResponse {
        struct PairBody: Encodable {
            let deviceName: String
            let baseUrl: String?
            let hostName: String?
            let nodeName: String?
            let scopes: [String]?
            let includeMailboxGrant: Bool
        }
        return try await send(
            path: "/companion/pair",
            method: "POST",
            body: try encoder.encode(
                PairBody(
                    deviceName: deviceName,
                    baseUrl: baseUrl,
                    hostName: hostName,
                    nodeName: hostName,
                    scopes: scopes,
                    includeMailboxGrant: includeMailboxGrant
                )
            )
        )
    }

    func getTunnelStatus() async throws -> TunnelStatus {
        try await send(path: "/tunnel/status", method: "GET", body: Optional<Data>.none)
    }

    func startTunnel(
        provider: String = "cloudflared_quick",
        publicUrl: String? = nil,
        tunnelToken: String? = nil
    ) async throws -> TunnelStatus {
        struct StartBody: Encodable {
            let provider: String
            let publicUrl: String?
            let tunnelToken: String?
        }
        return try await send(
            path: "/tunnel/start",
            method: "POST",
            body: try encoder.encode(StartBody(provider: provider, publicUrl: publicUrl, tunnelToken: tunnelToken)),
            longRunning: true
        )
    }

    func stopTunnel() async throws -> TunnelStatus {
        try await send(
            path: "/tunnel/stop",
            method: "POST",
            body: Optional<Data>.none,
            longRunning: true
        )
    }

    // MARK: - Profiles

    func listProfiles() async throws -> [Profile] {
        try await send(path: "/profiles", method: "GET", body: Optional<Data>.none)
    }

    func createProfile(_ spec: ProfileSpec) async throws -> Profile {
        try await send(path: "/profiles", method: "POST", body: try encoder.encode(spec))
    }

    func updateProfile(id: String, spec: ProfileSpec) async throws -> Profile {
        try await send(path: "/profiles/\(id)", method: "PATCH", body: try encoder.encode(spec))
    }

    func deleteProfile(id: String) async throws {
        _ = try await raw(path: "/profiles/\(id)", method: "DELETE", body: nil)
    }

    // MARK: - Launch

    private struct LaunchRequest: Encodable {
        let themed: Bool
    }

    func launch(profileId: String, themed: Bool = false) async throws -> Launched {
        try await send(
            path: "/profiles/\(profileId)/launch",
            method: "POST",
            body: try encoder.encode(LaunchRequest(themed: themed)),
            longRunning: true
        )
    }

    func stop(profileId: String) async throws {
        _ = try await raw(path: "/profiles/\(profileId)/stop", method: "POST", body: nil, longRunning: true)
    }

    // MARK: - Fingerprint

    /// Reports what a running profile's browser gives away about itself.
    ///
    /// POST, matching the server: this is not a read of the server's own state.
    /// It attaches to the browser and evaluates a probe in the page, which is a
    /// side effect on the target, so a client that retried it as a `GET` would
    /// re-probe on every prefetch.
    ///
    /// Throws `HollowAPIError.server(status: 409, …)` when the profile is not
    /// running, which is a conflict the user clears by launching it rather than
    /// a failure.
    func fingerprint(profileId: String) async throws -> FingerprintReport {
        try await send(
            path: "/profiles/\(profileId)/fingerprint",
            method: "POST",
            body: Optional<Data>.none
        )
    }

    /// Runs the 4-Pillar, 10-Gate Multiplicative Coherence & Hygiene Audit (works offline & live).
    func coherenceAudit(profileId: String) async throws -> CoherenceReport {
        try await send(
            path: "/profiles/\(profileId)/coherence",
            method: "GET",
            body: Optional<Data>.none,
            longRunning: true
        )
    }

    /// Stored profile signals in plain language. Does not open a browser.
    func fingerprintLab(profileId: String) async throws -> FingerprintLab {
        try await send(
            path: "/profiles/\(profileId)/fingerprint-lab",
            method: "GET",
            body: Optional<Data>.none
        )
    }

    /// Creates profiles from a `name,proxy,country,blueprint` spreadsheet.
    func importProfileSheet(csv: String) async throws -> SheetImportResult {
        struct Body: Encodable { var csv: String }
        return try await send(
            path: "/profiles/import-sheet",
            method: "POST",
            body: try encoder.encode(Body(csv: csv))
        )
    }

    /// Plain-text coherence receipt with cookies and full IP addresses removed.
    func coherenceReceipt(profileId: String) async throws -> String {
        let data = try await raw(
            path: "/profiles/\(profileId)/coherence/receipt",
            method: "GET",
            body: nil,
            longRunning: true,
            accept: "text/plain"
        )
        guard let text = String(data: data, encoding: .utf8) else {
            throw HollowAPIError.transport("Coherence receipt was not text.")
        }
        return text
    }

    /// Automatically repairs auto-fixable browser coherence & hygiene settings and returns the refreshed report.
    func fixCoherence(profileId: String) async throws -> CoherenceFixResult {
        try await send(
            path: "/profiles/\(profileId)/coherence/fix",
            method: "POST",
            body: Optional<Data>.none,
            longRunning: true
        )
    }

    /// Selectively purges WAF clearance cookies (`cf_clearance`, `_abck`, `datadome`, `_px3`,
    /// `reese84`, `aws-waf-token`) without touching authenticated login cookies.
    func purgeWafTokens(profileId: String) async throws -> WafPurgeResult {
        try await send(
            path: "/profiles/\(profileId)/cookies/purge-waf",
            method: "POST",
            body: Optional<Data>.none
        )
    }

    /// Lists persisted coherence audit history rows (`matrix_runs`) for a profile.
    func listCoherenceHistory(profileId: String, limit: Int = 10) async throws -> [MatrixRunRow] {
        try await send(
            path: "/profiles/\(profileId)/coherence/history",
            method: "GET",
            body: Optional<Data>.none,
            query: [URLQueryItem(name: "limit", value: String(limit))]
        )
    }

    private struct SetLifecycleBody: Encodable {
        let state: ProfileLifecycleState
        let cooldownMinutes: Int?
    }

    /// Updates a profile's lifecycle state (`quarantined`, `warming`, `ready`, `cooldown`, `burned`).
    func setProfileLifecycle(
        profileId: String,
        state: ProfileLifecycleState,
        cooldownMinutes: Int? = nil
    ) async throws -> Profile {
        try await send(
            path: "/profiles/\(profileId)/lifecycle",
            method: "POST",
            body: try encoder.encode(SetLifecycleBody(state: state, cooldownMinutes: cooldownMinutes))
        )
    }

    // MARK: - Proxies and appearance

    func listProxies() async throws -> [ProxyView] {
        try await send(path: "/proxies", method: "GET", body: Optional<Data>.none)
    }

    func createProxy(_ input: ProxyInput) async throws -> ProxyView {
        try await send(path: "/proxies", method: "POST", body: try encoder.encode(input))
    }

    func updateProxy(id: String, input: ProxyInput) async throws -> ProxyView {
        try await send(path: "/proxies/\(id)", method: "PUT", body: try encoder.encode(input))
    }

    func deleteProxy(id: String) async throws {
        _ = try await raw(path: "/proxies/\(id)", method: "DELETE", body: nil)
    }

    /// Probes a saved proxy (using its sealed credentials, or an optional draft
    /// override) through TCP, proxy handshake/auth, tunnel, live egress geo, and
    /// expectation matching.
    func testProxy(id: String, draft: ProxyInput? = nil) async throws -> ProxyTestReport {
        let body: Data? = try draft.map { try encoder.encode($0) }
        return try await send(
            path: "/proxies/\(id)/test",
            method: "POST",
            body: body,
            longRunning: true
        )
    }

    /// Probes an unsaved proxy draft without storing it on the server.
    func testProxyDraft(_ input: ProxyInput) async throws -> ProxyTestReport {
        try await send(
            path: "/proxies/test",
            method: "POST",
            body: try encoder.encode(input),
            longRunning: true
        )
    }

    /// Returns the latest persisted multi-stage probe per saved proxy (`GET /proxies/probes`).
    func listProxyProbes() async throws -> [String: ProxyTestReport] {
        try await send(
            path: "/proxies/probes",
            method: "GET",
            body: Optional<Data>.none
        )
    }

    func getSkin() async throws -> Skin {
        try await send(path: "/appearance", method: "GET", body: Optional<Data>.none)
    }

    func setSkin(_ skin: Skin) async throws -> Skin {
        try await send(path: "/appearance", method: "PUT", body: try encoder.encode(skin))
    }

    /// AI apps hollow-mcp has seen, with last-seen times (`GET /mcp/clients`).
    /// Older servers don't have this route; callers show nothing.
    func mcpClients() async throws -> MCPClientList {
        try await send(path: "/mcp/clients", method: "GET", body: Optional<Data>.none)
    }

    /// Maps every live profile ID to its CDP debug port (`GET /running`).
    func listRunning() async throws -> [String: Int] {
        try await send(path: "/running", method: "GET", body: Optional<Data>.none)
    }

    // MARK: - Cookies

    /// Lists the cookies the server knows about for a profile.
    ///
    /// Returns an empty array when the profile has no cookies, which is a valid
    /// state rather than an error.
    func listCookies(profileId: String) async throws -> [CookieItem] {
        try await send(
            path: "/profiles/\(profileId)/cookies",
            method: "GET",
            body: Optional<Data>.none
        )
    }

    /// Imports a cookie file (Netscape or JSON) for a profile.
    ///
    /// The server detects the format from the content, matching `core::cookie`'s
    /// `CookieFormat::detect`. The response tells the caller what was accepted
    /// and what was refused, with a reason per refusal.
    func importCookies(profileId: String, fileData: Data) async throws -> CookieImportResult {
        try await send(
            path: "/profiles/\(profileId)/cookies/import",
            method: "POST",
            body: fileData
        )
    }

    /// Grades a Netscape or JSON cookie file (`A`–`D`) before import without modifying any jar.
    func inspectCookieJar(fileData: Data, stripWaf: Bool = true) async throws -> CookieJarInspection {
        try await send(
            path: "/cookies/inspect",
            method: "POST",
            body: fileData,
            query: [URLQueryItem(name: "strip_waf", value: stripWaf ? "true" : "false")]
        )
    }

    /// Removes one cookie by name and domain.
    func deleteCookie(profileId: String, name: String, domain: String) async throws {
        let body = try encoder.encode(["name": name, "domain": domain])
        _ = try await raw(
            path: "/profiles/\(profileId)/cookies/delete",
            method: "POST",
            body: body
        )
    }

    /// Clears every cookie for a profile.
    func clearCookies(profileId: String) async throws {
        _ = try await raw(
            path: "/profiles/\(profileId)/cookies",
            method: "DELETE",
            body: nil
        )
    }

    /// Exports the jar as Netscape text or a JSON array (`GET …/cookies/export`).
    func exportCookies(profileId: String, format: CookieExportFormat) async throws -> Data {
        try await raw(
            path: "/profiles/\(profileId)/cookies/export",
            method: "GET",
            body: nil,
            query: [URLQueryItem(name: "format", value: format.rawValue)]
        )
    }

    // MARK: - Identities

    func listIdentities() async throws -> [GeoIdentity] {
        try await send(path: "/identities", method: "GET", body: Optional<Data>.none)
    }

    func getIdentity(id: String) async throws -> GeoIdentity {
        try await send(path: "/identities/\(id)", method: "GET", body: Optional<Data>.none)
    }

    func createIdentity(_ input: IdentityInput) async throws -> GeoIdentity {
        try await send(path: "/identities", method: "POST", body: try encoder.encode(input))
    }

    func updateIdentity(id: String, input: IdentityInput) async throws -> GeoIdentity {
        try await send(path: "/identities/\(id)", method: "PUT", body: try encoder.encode(input))
    }

    func deleteIdentity(id: String) async throws {
        _ = try await raw(path: "/identities/\(id)", method: "DELETE", body: nil)
    }

    // MARK: - Archives

    func exportProfileArchive(profileId: String) async throws -> ArchiveExport {
        try await send(
            path: "/profiles/\(profileId)/export",
            method: "POST",
            body: Optional<Data>.none
        )
    }

    func inspectArchive(path: String) async throws -> ArchiveInspectView {
        try await send(
            path: "/archives/inspect",
            method: "POST",
            body: try encoder.encode(ArchivePathBody(path: path))
        )
    }

    func importArchive(path: String) async throws -> Profile {
        try await send(
            path: "/archives/import",
            method: "POST",
            body: try encoder.encode(ArchivePathBody(path: path))
        )
    }

    // MARK: - Agent

    func startTask(profileId: String, spec: AgentTaskSpec) async throws -> AgentTaskView {
        try await send(
            path: "/profiles/\(profileId)/task",
            method: "POST",
            body: try encoder.encode(spec)
        )
    }

    func listTasks() async throws -> [AgentTaskView] {
        try await send(path: "/tasks", method: "GET", body: Optional<Data>.none)
    }

    func getTask(id: String) async throws -> AgentTaskView {
        try await send(path: "/tasks/\(id)", method: "GET", body: Optional<Data>.none)
    }

    func cancelTask(id: String) async throws -> AgentTaskView {
        try await send(path: "/tasks/\(id)/cancel", method: "POST", body: Optional<Data>.none)
    }

    func resumeTask(
        id: String,
        operatorNote: String? = nil,
        editedPlanSteps: [String]? = nil
    ) async throws -> AgentTaskView {
        try await send(
            path: "/tasks/\(id)/resume",
            method: "POST",
            body: try encoder.encode(
                ResumeTaskBody(operatorNote: operatorNote, editedPlanSteps: editedPlanSteps)
            )
        )
    }

    func yieldTask(id: String, reason: String? = nil) async throws -> AgentTaskView {
        try await send(
            path: "/tasks/\(id)/yield",
            method: "POST",
            body: try encoder.encode(YieldTaskBody(reason: reason))
        )
    }

    func nudgeTask(id: String, message: String) async throws -> AgentTaskView {
        try await send(
            path: "/tasks/\(id)/nudge",
            method: "POST",
            body: try encoder.encode(NudgeTaskBody(message: message))
        )
    }

    func pauseTask(id: String) async throws -> AgentTaskView {
        try await send(path: "/tasks/\(id)/pause", method: "POST", body: Optional<Data>.none)
    }

    func takeoverTask(id: String) async throws -> AgentTaskView {
        try await send(path: "/tasks/\(id)/takeover", method: "POST", body: Optional<Data>.none)
    }

    func handbackTask(id: String, operatorNote: String? = nil) async throws -> AgentTaskView {
        try await send(
            path: "/tasks/\(id)/handback",
            method: "POST",
            body: try encoder.encode(ResumeTaskBody(operatorNote: operatorNote))
        )
    }

    func messageTask(id: String, text: String) async throws -> AgentTaskView {
        try await send(
            path: "/tasks/\(id)/message",
            method: "POST",
            body: try encoder.encode(TaskMessageBody(text: text))
        )
    }

    func extendTask(id: String, extraSecs: UInt64 = 900) async throws -> AgentTaskView {
        try await send(
            path: "/tasks/\(id)/extend",
            method: "POST",
            body: try encoder.encode(TaskExtendBody(extraSecs: extraSecs))
        )
    }

    func approveTask(id: String) async throws -> AgentTaskView {
        try await send(path: "/tasks/\(id)/approve", method: "POST", body: Optional<Data>.none)
    }

    func setTaskAutoApprove(id: String, enabled: Bool = true) async throws -> AgentTaskView {
        struct AutoApproveRequestBody: Encodable {
            let enabled: Bool
        }
        return try await send(
            path: "/tasks/\(id)/auto-approve",
            method: "POST",
            body: try encoder.encode(AutoApproveRequestBody(enabled: enabled))
        )
    }

    func setTaskMaxSteps(id: String, maxSteps: Int) async throws -> AgentTaskView {
        struct MaxStepsRequestBody: Encodable {
            let maxSteps: Int
        }
        return try await send(
            path: "/tasks/\(id)/max-steps",
            method: "POST",
            body: try encoder.encode(MaxStepsRequestBody(maxSteps: max(1, min(maxSteps, 200))))
        )
    }

    func skipTask(id: String) async throws -> AgentTaskView {
        try await send(path: "/tasks/\(id)/skip", method: "POST", body: Optional<Data>.none)
    }

    func continueTask(id: String, extraSteps: Int? = nil) async throws -> AgentTaskView {
        try await send(
            path: "/tasks/\(id)/continue",
            method: "POST",
            body: try encoder.encode(TaskContinueBody(extraSteps: extraSteps))
        )
    }

    func taskArtifact(id: String, name: String) async throws -> Data {
        try await raw(path: "/tasks/\(id)/artifacts/\(name)", method: "GET", body: Optional<Data>.none)
    }

    func openProfileWindow(profileId: String) async throws -> OpenWindowView {
        try await send(
            path: "/profiles/\(profileId)/open-window",
            method: "POST",
            body: Optional<Data>.none
        )
    }

    /// Streams workspace-wide live agent SSE events (`GET /agent/events`).
    /// Parses raw UTF-8 newline boundaries directly so blank `\n\n` frame delimiters
    /// flush events immediately without `AsyncLineSequence` empty-line elision.
    func streamAgentEvents(
        onConnected: (@Sendable () async -> Void)? = nil,
        onEvent: @Sendable (String, String) async -> Void
    ) async throws {
        let url = baseURL.appending(path: "/agent/events")
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.setValue("text/event-stream", forHTTPHeaderField: "Accept")

        let (bytes, response) = try await Self.sseSession.bytes(for: request)
        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            let status = (response as? HTTPURLResponse)?.statusCode ?? 0
            throw HollowAPIError.server(status: status, message: "SSE stream refused (\(status))")
        }
        await onConnected?()

        var lineBuffer = Data()
        var currentEvent = "message"
        var dataLines: [String] = []

        for try await byte in bytes {
            if Task.isCancelled { break }
            if byte == 0x0A { // '\n'
                if lineBuffer.last == 0x0D {
                    lineBuffer.removeLast()
                }
                let line = String(decoding: lineBuffer, as: UTF8.self)
                lineBuffer.removeAll(keepingCapacity: true)

                if line.isEmpty {
                    if !dataLines.isEmpty {
                        let payload = dataLines.joined(separator: "\n")
                        await onEvent(currentEvent, payload)
                    }
                    currentEvent = "message"
                    dataLines.removeAll(keepingCapacity: true)
                } else if line.hasPrefix(":") {
                    // SSE keep-alive comment
                    continue
                } else if line.hasPrefix("event:") {
                    currentEvent = line.dropFirst(6).trimmingCharacters(in: .whitespaces)
                } else if line.hasPrefix("data:") {
                    var value = String(line.dropFirst(5))
                    if value.hasPrefix(" ") {
                        value.removeFirst()
                    }
                    dataLines.append(value)
                }
            } else {
                lineBuffer.append(byte)
            }
        }
    }

    func listProfileTabs(profileId: String) async throws -> [ProfileTabView] {
        try await send(
            path: "/profiles/\(profileId)/tabs",
            method: "GET",
            body: Optional<Data>.none
        )
    }

    func listVaultSecretChips() async throws -> [VaultSecretChipView] {
        try await send(path: "/vault/secrets", method: "GET", body: Optional<Data>.none)
    }

    func listPlaybooks() async throws -> [PlaybookSummaryView] {
        try await send(path: "/playbooks", method: "GET", body: Optional<Data>.none)
    }

    func createPlaybook(_ input: PlaybookCreateInputModel) async throws -> PlaybookSummaryView {
        try await send(path: "/playbooks", method: "POST", body: try encoder.encode(input))
    }

    func runPlaybook(
        profileId: String,
        playbookId: String,
        params: [String: String] = [:]
    ) async throws -> PlaybookRunResponseView {
        try await send(
            path: "/profiles/\(profileId)/playbooks/\(playbookId)/run",
            method: "POST",
            body: try encoder.encode(RunPlaybookBody(params: params)),
            longRunning: true
        )
    }

    func deletePlaybook(id: String) async throws {
        _ = try await raw(path: "/playbooks/\(id)", method: "DELETE", body: nil)
    }

    func promotePlaybookHeals(playbookId: String, healIds: [String] = []) async throws -> PlaybookSummaryView {
        try await send(
            path: "/playbooks/\(playbookId)/promote-heals",
            method: "POST",
            body: try encoder.encode(PromoteHealsBody(healIds: healIds))
        )
    }

    func discardPlaybookHeals(playbookId: String) async throws -> PlaybookSummaryView {
        try await send(
            path: "/playbooks/\(playbookId)/heals",
            method: "DELETE",
            body: Optional<Data>.none
        )
    }

    func createVaultSecret(_ input: VaultSecretInputModel) async throws -> VaultSecretChipView {
        try await send(path: "/vault/secrets", method: "POST", body: try encoder.encode(input))
    }

    func updateVaultSecret(id: String, input: VaultSecretInputModel) async throws -> VaultSecretChipView {
        try await send(path: "/vault/secrets/\(id)", method: "PUT", body: try encoder.encode(input))
    }

    func deleteVaultSecret(id: String) async throws {
        _ = try await raw(path: "/vault/secrets/\(id)", method: "DELETE", body: nil)
    }

    func downloadVaultSecretsTemplateCsv() async throws -> Data {
        try await raw(
            path: "/vault/secrets/template.csv",
            method: "GET",
            body: nil,
            accept: "text/csv"
        )
    }

    func importVaultSecretsCsv(
        csv: String,
        duplicateMode: VaultCsvDuplicateMode = .skip
    ) async throws -> VaultSecretsCsvImportResultModel {
        let body = VaultCsvImportBodyModel(csv: csv, duplicateMode: duplicateMode)
        return try await send(
            path: "/vault/secrets/import-csv",
            method: "POST",
            body: try encoder.encode(body),
            longRunning: true
        )
    }

    // MARK: - Blind-Handle Encrypted Autofill Vault

    func listAutofillPresets(kind: String? = nil) async throws -> [AutofillPresetViewModel] {
        let path = kind.map { "/autofill/presets?kind=\($0)" } ?? "/autofill/presets"
        return try await send(path: path, method: "GET", body: Optional<Data>.none)
    }

    func downloadAutofillPresetsTemplateCsv(kind: String? = nil) async throws -> Data {
        let path = kind.map { "/autofill/presets/template.csv?kind=\($0)" } ?? "/autofill/presets/template.csv"
        return try await raw(
            path: path,
            method: "GET",
            body: nil,
            accept: "text/csv"
        )
    }

    func importAutofillPresetsCsv(
        csv: String,
        defaultKind: String? = nil,
        duplicateMode: VaultCsvDuplicateMode = .skip
    ) async throws -> AutofillCsvImportResultModel {
        let body = VaultCsvImportBodyModel(
            csv: csv,
            duplicateMode: duplicateMode,
            defaultKind: defaultKind
        )
        return try await send(
            path: "/autofill/presets/import-csv",
            method: "POST",
            body: try encoder.encode(body),
            longRunning: true
        )
    }

    func createAutofillPreset(_ input: AutofillPresetInputModel) async throws -> AutofillPresetViewModel {
        try await send(path: "/autofill/presets", method: "POST", body: try encoder.encode(input))
    }

    func updateAutofillPreset(id: String, input: AutofillPresetInputModel) async throws -> AutofillPresetViewModel {
        try await send(path: "/autofill/presets/\(id)", method: "PUT", body: try encoder.encode(input))
    }

    func deleteAutofillPreset(id: String) async throws {
        _ = try await raw(path: "/autofill/presets/\(id)", method: "DELETE", body: nil)
    }

    func listAutofillApprovals() async throws -> [PendingFillApprovalViewModel] {
        try await send(path: "/autofill/approvals", method: "GET", body: Optional<Data>.none)
    }

    func approveAutofillRequest(id: String, body: ApproveFillBodyModel) async throws -> ExecuteFillResultModel {
        try await send(
            path: "/autofill/approvals/\(id)/approve",
            method: "POST",
            body: try encoder.encode(body)
        )
    }

    func rejectAutofillRequest(id: String, body: RejectFillBodyModel) async throws -> AutofillReceiptViewModel {
        try await send(
            path: "/autofill/approvals/\(id)/reject",
            method: "POST",
            body: try encoder.encode(body)
        )
    }

    func listAutofillReceipts(limit: Int = 50) async throws -> [AutofillReceiptViewModel] {
        try await send(
            path: "/autofill/receipts",
            method: "GET",
            body: Optional<Data>.none,
            query: [URLQueryItem(name: "limit", value: String(limit))]
        )
    }

    func listCardTransactions(
        profileId: String? = nil,
        cardId: String? = nil,
        limit: Int = 50
    ) async throws -> [CardTransactionViewModel] {
        var q = [URLQueryItem(name: "limit", value: String(limit))]
        if let profileId, !profileId.isEmpty {
            q.append(URLQueryItem(name: "profile_id", value: profileId))
        }
        if let cardId, !cardId.isEmpty {
            q.append(URLQueryItem(name: "card_id", value: cardId))
        }
        return try await send(
            path: "/cards/transactions",
            method: "GET",
            body: Optional<Data>.none,
            query: q
        )
    }

    func recordCardTransaction(_ input: CardTransactionInputModel) async throws -> CardTransactionOutcomeModel {
        try await send(
            path: "/cards/transactions",
            method: "POST",
            body: try encoder.encode(input)
        )
    }

    func resetCardCooldown(cardId: String, profileId: String? = nil) async throws -> AutofillPresetViewModel {
        struct ResetBody: Encodable { let profileId: String? }
        return try await send(
            path: "/cards/\(cardId)/reset-cooldown",
            method: "POST",
            body: try encoder.encode(ResetBody(profileId: profileId))
        )
    }

    func compileTaskPlaybook(
        taskId: String,
        name: String? = nil,
        description: String? = nil
    ) async throws -> PlaybookSummaryView {
        struct CompileBody: Encodable {
            let name: String?
            let description: String?
        }
        return try await send(
            path: "/tasks/\(taskId)/compile-playbook",
            method: "POST",
            body: try encoder.encode(CompileBody(name: name, description: description))
        )
    }

    func pinElementOnTask(
        taskId: String,
        selector: String,
        label: String? = nil,
        note: String? = nil
    ) async throws -> AgentTaskView {
        struct PinBody: Encodable {
            let selector: String
            let label: String?
            let note: String?
        }
        return try await send(
            path: "/tasks/\(taskId)/pin",
            method: "POST",
            body: try encoder.encode(PinBody(selector: selector, label: label, note: note))
        )
    }

    func getProfileAgentNotes(profileId: String) async throws -> String {
        struct NotesView: Decodable { let notes: String }
        let res: NotesView = try await send(
            path: "/profiles/\(profileId)/agent-notes",
            method: "GET",
            body: Optional<Data>.none
        )
        return res.notes
    }

    func saveProfileAgentNotes(profileId: String, notes: String) async throws -> String {
        struct NotesBody: Encodable { let notes: String }
        struct NotesView: Decodable { let notes: String }
        let res: NotesView = try await send(
            path: "/profiles/\(profileId)/agent-notes",
            method: "PUT",
            body: try encoder.encode(NotesBody(notes: notes))
        )
        return res.notes
    }

    func listBatches() async throws -> [BatchViewModel] {
        try await send(path: "/batches", method: "GET", body: Optional<Data>.none)
    }

    func startBatch(_ spec: BatchSpecInputModel) async throws -> BatchViewModel {
        try await send(path: "/batches", method: "POST", body: try encoder.encode(spec))
    }

    func cancelBatch(id: String) async throws -> BatchViewModel {
        try await send(path: "/batches/\(id)/cancel", method: "POST", body: Optional<Data>.none)
    }

    func listSchedules() async throws -> [ScheduleViewModel] {
        try await send(path: "/agent/schedules", method: "GET", body: Optional<Data>.none)
    }

    func upsertSchedule(_ spec: ScheduleSpecModel) async throws -> ScheduleViewModel {
        try await send(path: "/agent/schedules", method: "POST", body: try encoder.encode(spec))
    }

    func setScheduleActive(id: String, active: Bool) async throws -> ScheduleViewModel {
        struct ActiveBody: Encodable { let active: Bool }
        return try await send(
            path: "/agent/schedules/\(id)/active",
            method: "PUT",
            body: try encoder.encode(ActiveBody(active: active))
        )
    }

    func deleteSchedule(id: String) async throws {
        _ = try await raw(path: "/agent/schedules/\(id)", method: "DELETE", body: nil)
    }

    func getAgentBudget() async throws -> AgentBudgetModel {
        try await send(path: "/agent/budget", method: "GET", body: Optional<Data>.none)
    }

    func listScopedTokens() async throws -> [ScopedTokenViewModel] {
        try await send(path: "/auth/tokens", method: "GET", body: Optional<Data>.none)
    }

    func mintScopedToken(_ input: ScopedTokenInputModel) async throws -> MintedScopedTokenModel {
        try await send(path: "/auth/tokens", method: "POST", body: try encoder.encode(input))
    }

    func revokeScopedToken(id: String) async throws {
        _ = try await raw(path: "/auth/tokens/\(id)", method: "DELETE", body: nil)
    }

    func listProfileOriginTrust(profileId: String) async throws -> [OriginTrustModel] {
        try await send(
            path: "/profiles/\(profileId)/trust",
            method: "GET",
            body: Optional<Data>.none
        )
    }

    func resetProfileOriginTrust(profileId: String, origin: String? = nil) async throws {
        let q = origin.map { [URLQueryItem(name: "origin", value: $0)] } ?? []
        _ = try await raw(
            path: "/profiles/\(profileId)/trust",
            method: "DELETE",
            body: nil,
            query: q
        )
    }

    func getAgentConfig() async throws -> AgentConfigView {
        try await send(path: "/agent/config", method: "GET", body: Optional<Data>.none)
    }

    func getAgentConfigHealth() async throws -> AgentConfigHealth {
        try await send(path: "/agent/config/health", method: "GET", body: Optional<Data>.none)
    }

    func setAgentConfig(_ input: AgentConfigInput) async throws -> AgentConfigView {
        try await send(path: "/agent/config", method: "PUT", body: try encoder.encode(input))
    }

    func getHarnessStatus() async throws -> HarnessStatusViewModel {
        try await send(path: "/harnesses/status", method: "GET", body: Optional<Data>.none)
    }

    func installHarness(version: String? = nil) async throws -> HarnessStatusViewModel {
        struct InstallBody: Encodable { let version: String? }
        return try await send(
            path: "/harnesses/install",
            method: "POST",
            body: try encoder.encode(InstallBody(version: version)),
            longRunning: true
        )
    }

    func getGrokAuthStatus() async throws -> GrokAuthStatusModel {
        try await send(path: "/harnesses/grok/auth", method: "GET", body: Optional<Data>.none)
    }

    func startGrokLogin(mode: String = "oauth") async throws -> GrokAuthStatusModel {
        struct LoginBody: Encodable { let mode: String }
        return try await send(
            path: "/harnesses/grok/login",
            method: "POST",
            body: try encoder.encode(LoginBody(mode: mode)),
            longRunning: true
        )
    }

    func logoutGrok() async throws -> GrokAuthStatusModel {
        try await send(
            path: "/harnesses/grok/logout",
            method: "POST",
            body: Optional<Data>.none
        )
    }

    // MARK: - Zero-Knowledge Cloud Vault

    func getCloudSyncStatus() async throws -> CloudSyncStatusModel {
        try await send(path: "/cloud-sync/status", method: "GET", body: Optional<Data>.none)
    }

    func generateCloudVaultKey() async throws -> GeneratedVaultKeyModel {
        try await send(path: "/cloud-sync/generate-key", method: "POST", body: Optional<Data>.none)
    }

    func updateCloudSyncConfig(_ input: CloudSyncConfigInputModel) async throws -> CloudSyncStatusModel {
        try await send(
            path: "/cloud-sync/config",
            method: "PUT",
            body: try encoder.encode(input),
            longRunning: true
        )
    }

    func disconnectCloudSync() async throws -> CloudSyncStatusModel {
        try await send(path: "/cloud-sync/config", method: "DELETE", body: Optional<Data>.none)
    }

    func pushCloudSync() async throws -> CloudSyncRunResultModel {
        try await send(
            path: "/cloud-sync/push",
            method: "POST",
            body: Optional<Data>.none,
            longRunning: true
        )
    }

    func pullCloudSync() async throws -> CloudSyncRunResultModel {
        try await send(
            path: "/cloud-sync/pull",
            method: "POST",
            body: Optional<Data>.none,
            longRunning: true
        )
    }

    func listCloudLeases() async throws -> [CloudLeaseModel] {
        try await send(path: "/cloud-sync/leases", method: "GET", body: Optional<Data>.none)
    }

    func forceReleaseCloudLease(profileId: String) async throws {
        _ = try await raw(path: "/cloud-sync/leases/\(profileId)", method: "DELETE", body: nil)
    }

    // MARK: - Mirrored Focus Browser & Activity

    func getProfileAgentMirror(profileId: String) async throws -> AgentMirrorFrameModel {
        try await send(
            path: "/profiles/\(profileId)/agent-mirror",
            method: "GET",
            body: Optional<Data>.none
        )
    }

    func listAgentActivity(
        limit: Int = 120,
        source: String? = nil,
        profileId: String? = nil
    ) async throws -> [AgentActivityLogEntryModel] {
        var params = ["limit=\(limit)"]
        if let source, !source.isEmpty {
            params.append("source=\(source)")
        }
        if let profileId, !profileId.isEmpty {
            params.append("profile_id=\(profileId)")
        }
        return try await send(
            path: "/agent/activity?\(params.joined(separator: "&"))",
            method: "GET",
            body: Optional<Data>.none
        )
    }

    func listScheduleRuns(id: String) async throws -> [ScheduleRunEntryModel] {
        struct RunsEnvelope: Decodable {
            let runs: [ScheduleRunEntryModel]
        }
        let body = try await raw(path: "/agent/schedules/\(id)/runs", method: "GET", body: nil)
        if let env = try? decoder.decode(RunsEnvelope.self, from: body) {
            return env.runs
        }
        return try decoder.decode([ScheduleRunEntryModel].self, from: body)
    }

    // MARK: - Transport

    /// Performs one request and decodes a success body.
    ///
    /// The response is reduced to `Data` plus a status code *inside* this
    /// nonisolated function, so nothing non-`Sendable` ever crosses back out
    /// across an actor boundary.
    private func send<T: Decodable>(
        path: String,
        method: String,
        body: Data?,
        query: [URLQueryItem] = [],
        longRunning: Bool = false
    ) async throws -> T {
        let data = try await raw(path: path, method: method, body: body, query: query, longRunning: longRunning)
        if T.self == Empty.self {
            return Empty() as! T
        }
        do {
            return try decoder.decode(T.self, from: data)
        } catch {
            throw HollowAPIError.transport("Could not read the server's reply: \(error.localizedDescription)")
        }
    }

    private func raw(
        path: String,
        method: String,
        body: Data?,
        query: [URLQueryItem] = [],
        longRunning: Bool = false,
        accept: String = "application/json"
    ) async throws -> Data {
        // `appending(path:)` percent-encodes `?` and `&`, so query strings must
        // go through URLComponents rather than being glued onto the path.
        var components = URLComponents(url: baseURL.appending(path: path), resolvingAgainstBaseURL: false)!
        if !query.isEmpty {
            components.queryItems = query
        }
        guard let url = components.url else {
            throw HollowAPIError.transport("Could not build a request URL.")
        }
        var request = URLRequest(url: url)
        request.httpMethod = method
        if let body {
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.setValue(accept, forHTTPHeaderField: "Accept")

        let data: Data
        let status: Int
        do {
            let session = longRunning ? Self.longSession : Self.session
            let (responseData, response) = try await session.data(for: request)
            guard let http = response as? HTTPURLResponse else {
                throw HollowAPIError.transport("The server replied in a form this app cannot read.")
            }
            data = responseData
            status = http.statusCode
        } catch let error as HollowAPIError {
            throw error
        } catch {
            throw HollowAPIError.transport("Could not reach the server: \(error.localizedDescription)")
        }

        guard (200..<300).contains(status) else {
            let parsed = try? decoder.decode(ServerErrorBody.self, from: data)
            throw HollowAPIError.from(status: status, body: parsed)
        }
        return data
    }

    /// Stands in for a 204, which carries no body to decode.
    private struct Empty: Decodable {
        init() {}
    }
}
