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

    /// Chrome launch/stop can take well over 10s while the engine starts.
    private static let longSession: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 120
        config.timeoutIntervalForResource = 180
        config.waitsForConnectivity = false
        return URLSession(configuration: config)
    }()

    private let decoder: JSONDecoder = {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return d
    }()

    private let encoder: JSONEncoder = {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        return e
    }()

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
            body: Optional<Data>.none
        )
    }

    /// Automatically repairs auto-fixable browser coherence & hygiene settings and returns the
    /// refreshed report. With `finding`, repairs only that finding and leaves the rest alone.
    func fixCoherence(profileId: String, finding: String? = nil) async throws -> CoherenceFixResult {
        guard let path = Self.coherenceFixPath(profileId: profileId, finding: finding) else {
            throw HollowAPIError.transport("That finding can't be fixed from here.")
        }
        return try await send(path: path, method: "POST", body: Optional<Data>.none)
    }

    /// `/profiles/{id}/coherence/fix`, or `/fix/{finding}` for one finding. Finding ids are
    /// snake_case words; anything else is refused rather than put into a URL path.
    static func coherenceFixPath(profileId: String, finding: String?) -> String? {
        let base = "/profiles/\(profileId)/coherence/fix"
        guard let finding else { return base }
        let allowed = Set("abcdefghijklmnopqrstuvwxyz0123456789_")
        guard !finding.isEmpty, finding.count <= 64, finding.allSatisfy({ allowed.contains($0) }) else {
            return nil
        }
        return "\(base)/\(finding)"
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

    func getSkin() async throws -> Skin {
        try await send(path: "/appearance", method: "GET", body: Optional<Data>.none)
    }

    func setSkin(_ skin: Skin) async throws -> Skin {
        try await send(path: "/appearance", method: "PUT", body: try encoder.encode(skin))
    }

    struct MCPTool: Decodable, Equatable, Sendable {
        let name: String
        let description: String
    }

    struct MCPToolCatalog: Decodable, Equatable, Sendable {
        let count: Int
        let tools: [MCPTool]
    }

    /// The MCP tool catalogue the server's `hollow-mcp` serves (`GET /mcp/tools`).
    /// Older servers don't have this route; callers fall back to the built-in list.
    func mcpTools() async throws -> MCPToolCatalog {
        try await send(path: "/mcp/tools", method: "GET", body: Optional<Data>.none)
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

    func resumeTask(id: String, operatorNote: String? = nil) async throws -> AgentTaskView {
        try await send(
            path: "/tasks/\(id)/resume",
            method: "POST",
            body: try encoder.encode(ResumeTaskBody(operatorNote: operatorNote))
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

    func listRecipes() async throws -> [AgentRecipe] {
        try await send(path: "/agent/recipes", method: "GET", body: Optional<Data>.none)
    }

    func upsertRecipe(_ input: AgentRecipeInput) async throws -> AgentRecipe {
        try await send(path: "/agent/recipes", method: "POST", body: try encoder.encode(input))
    }

    func createSchedule(_ input: AgentScheduleInput) async throws -> AgentScheduleView {
        try await send(path: "/agent/schedules", method: "POST", body: try encoder.encode(input))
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
        longRunning: Bool = false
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
