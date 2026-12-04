import Foundation

nonisolated enum HollowAPIError: LocalizedError, Sendable {
    case server(status: Int, message: String)
    case proxyCredential(status: Int, message: String, proxyId: String, proxyName: String)
    case transport(String)
    /// The request never reached the server (no network, host down, timeout).
    case unreachable(String)

    var errorDescription: String? {
        switch self {
        case let .server(_, message): message
        case let .proxyCredential(_, message, _, proxyName): "\(message) (proxy: \(proxyName))"
        case let .transport(detail): detail
        case let .unreachable(detail): detail
        }
    }

    var isUnreachable: Bool {
        if case .unreachable = self { return true }
        return false
    }

    /// Worth sending again later: the server was not reached, or it (or the
    /// tunnel in front of it) failed temporarily.
    var isRetryable: Bool {
        switch self {
        case .unreachable: true
        case let .server(status, message):
            status >= 500 || status == 408 || status == 429
                || (status == 409 && message.contains("idempotency_in_flight"))
        default: false
        }
    }

    /// A conflict the user can clear themselves (launch first, stop first…).
    var isConflict: Bool {
        switch self {
        case let .server(status, _): status == 409
        case .proxyCredential: true
        case .transport, .unreachable: false
        }
    }

    var isUnauthorized: Bool {
        if case let .server(status, _) = self { return status == 401 || status == 403 }
        return false
    }

    static func from(status: Int, body: ServerErrorBody?) -> HollowAPIError {
        guard let body else {
            return .server(status: status, message: HTTPURLResponse.localizedString(forStatusCode: status).capitalized)
        }
        let message = (body.message?.isEmpty == false ? body.message : nil) ?? body.error
        if body.code == "proxy_credential_unlock", let pid = body.subjectId, !pid.isEmpty {
            return .proxyCredential(status: status, message: message, proxyId: pid, proxyName: body.subjectName ?? pid)
        }
        return .server(status: status, message: message)
    }
}

/// Typed client for the Hollow HTTP API: snake_case JSON both ways, bearer
/// token on every call (including `/healthz`).
nonisolated struct APIClient: Sendable {
    let baseURL: URL
    let token: String
    /// Sent as `Idempotency-Key` so a retried write runs once on the server.
    var idempotencyKey: String? = nil

    /// A copy that sends `key` as the `Idempotency-Key` header.
    func keyed(_ key: String) -> APIClient {
        var copy = self
        copy.idempotencyKey = key
        return copy
    }

    /// Encodes a request body the way the API expects (snake_case keys).
    static func encodeBody<T: Encodable>(_ value: T) throws -> Data {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        return try e.encode(value)
    }

    /// Replays a queued write exactly as it was recorded.
    @discardableResult
    func replay(method: String, path: String, body: Data?, long: Bool = false) async throws -> Data {
        try await raw(path, method, body: body, long: long)
    }

    private static let session: URLSession = {
        let c = URLSessionConfiguration.ephemeral
        c.timeoutIntervalForRequest = 15
        c.timeoutIntervalForResource = 30
        c.waitsForConnectivity = false
        return URLSession(configuration: c)
    }()

    /// Chrome launch/stop and proxy probes can take a while.
    private static let longSession: URLSession = {
        let c = URLSessionConfiguration.ephemeral
        c.timeoutIntervalForRequest = 120
        c.timeoutIntervalForResource = 180
        c.waitsForConnectivity = false
        return URLSession(configuration: c)
    }()

    private var decoder: JSONDecoder {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return d
    }

    private var encoder: JSONEncoder {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        return e
    }

    // MARK: Lifecycle
    func health() async throws { _ = try await raw("/healthz", "GET") }
    func listRunning() async throws -> [String: Int] { try await send("/running", "GET") }

    // MARK: Profiles
    func listProfiles() async throws -> [Profile] { try await send("/profiles", "GET") }
    func createProfile(_ spec: ProfileSpec) async throws -> Profile { try await send("/profiles", "POST", body: encoder.encode(spec)) }
    func updateProfile(id: String, spec: ProfileSpec) async throws -> Profile { try await send("/profiles/\(id)", "PATCH", body: encoder.encode(spec)) }
    func deleteProfile(id: String) async throws { _ = try await raw("/profiles/\(id)", "DELETE") }

    private struct LaunchRequest: Encodable { let themed: Bool }
    func launch(profileId: String, themed: Bool = false) async throws -> Launched {
        try await send("/profiles/\(profileId)/launch", "POST", body: encoder.encode(LaunchRequest(themed: themed)), long: true)
    }
    func stop(profileId: String) async throws { _ = try await raw("/profiles/\(profileId)/stop", "POST", long: true) }

    // MARK: Checks
    func coherence(profileId: String) async throws -> CoherenceReport { try await send("/profiles/\(profileId)/coherence", "GET") }
    func fixCoherence(profileId: String) async throws -> CoherenceFixResult { try await send("/profiles/\(profileId)/coherence/fix", "POST") }
    func purgeWaf(profileId: String) async throws -> WafPurgeResult { try await send("/profiles/\(profileId)/cookies/purge-waf", "POST") }

    // MARK: Proxies
    func listProxies() async throws -> [ProxyView] { try await send("/proxies", "GET") }
    func createProxy(_ input: ProxyInput) async throws -> ProxyView { try await send("/proxies", "POST", body: encoder.encode(input)) }
    func updateProxy(id: String, input: ProxyInput) async throws -> ProxyView { try await send("/proxies/\(id)", "PUT", body: encoder.encode(input)) }
    func deleteProxy(id: String) async throws { _ = try await raw("/proxies/\(id)", "DELETE") }
    func testProxy(id: String) async throws -> ProxyTestReport { try await send("/proxies/\(id)/test", "POST", long: true) }
    func testProxyDraft(_ input: ProxyInput) async throws -> ProxyTestReport { try await send("/proxies/test", "POST", body: encoder.encode(input), long: true) }

    // MARK: Identities
    func listIdentities() async throws -> [GeoIdentity] { try await send("/identities", "GET") }
    func createIdentity(_ input: IdentityInput) async throws -> GeoIdentity { try await send("/identities", "POST", body: encoder.encode(input)) }
    func updateIdentity(id: String, input: IdentityInput) async throws -> GeoIdentity { try await send("/identities/\(id)", "PUT", body: encoder.encode(input)) }
    func deleteIdentity(id: String) async throws { _ = try await raw("/identities/\(id)", "DELETE") }

    // MARK: Archives
    func exportArchive(profileId: String) async throws -> ArchiveExport { try await send("/profiles/\(profileId)/export", "POST") }
    func inspectArchive(path: String) async throws -> ArchiveInspectView { try await send("/archives/inspect", "POST", body: encoder.encode(ArchivePathBody(path: path))) }
    func importArchive(path: String) async throws -> Profile { try await send("/archives/import", "POST", body: encoder.encode(ArchivePathBody(path: path))) }

    // MARK: Agent
    func startTask(profileId: String, spec: AgentTaskSpec) async throws -> AgentTaskView { try await send("/profiles/\(profileId)/task", "POST", body: encoder.encode(spec)) }
    func listTasks() async throws -> [AgentTaskView] { try await send("/tasks", "GET") }
    func getTask(id: String) async throws -> AgentTaskView { try await send("/tasks/\(id)", "GET") }
    func cancelTask(id: String) async throws -> AgentTaskView { try await send("/tasks/\(id)/cancel", "POST") }
    func resumeTask(id: String, note: String?) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/resume", "POST", body: encoder.encode(ResumeTaskBody(operatorNote: note)))
    }
    func nudgeTask(id: String, message: String) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/nudge", "POST", body: encoder.encode(NudgeTaskBody(message: message)))
    }
    func yieldTask(id: String, reason: String? = nil) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/yield", "POST", body: encoder.encode(YieldTaskBody(reason: reason)))
    }
    func approveTask(id: String) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/approve", "POST")
    }
    private struct AutoApproveBody: Encodable { let enabled: Bool }
    func setTaskAutoApprove(id: String, enabled: Bool = true) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/auto-approve", "POST", body: encoder.encode(AutoApproveBody(enabled: enabled)))
    }
    private struct MaxStepsBody: Encodable { let maxSteps: Int }
    func setTaskMaxSteps(id: String, maxSteps: Int) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/max-steps", "POST", body: encoder.encode(MaxStepsBody(maxSteps: max(1, min(maxSteps, 200)))))
    }
    func skipTask(id: String) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/skip", "POST")
    }
    func pauseTask(id: String) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/pause", "POST")
    }
    func takeoverTask(id: String) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/takeover", "POST")
    }
    func handbackTask(id: String, note: String? = nil) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/handback", "POST", body: encoder.encode(ResumeTaskBody(operatorNote: note)))
    }
    private struct ExtendBody: Encodable { let extraSecs: UInt64 }
    func extendTask(id: String, extraSecs: UInt64 = 3600) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/extend", "POST", body: encoder.encode(ExtendBody(extraSecs: extraSecs)))
    }
    private struct ContinueBody: Encodable { let extraSteps: Int? }
    func continueTask(id: String, extraSteps: Int? = 10) async throws -> AgentTaskView {
        try await send("/tasks/\(id)/continue", "POST", body: encoder.encode(ContinueBody(extraSteps: extraSteps)))
    }
    func viewportFrame(profileId: String) async throws -> ViewportFrame {
        try await send("/profiles/\(profileId)/viewport/frame", "GET")
    }

    /// Streams live Server-Sent Events from `/agent/events`.
    /// Uses `POST` on `*.trycloudflare.com` Quick Tunnels so Cloudflare flushes SSE chunks unbuffered.
    func streamEvents() -> AsyncThrowingStream<AgentSSEEvent, Error> {
        let url = endpointURL("/agent/events")
        let bearer = token
        let usePost = baseURL.host?.lowercased().hasSuffix(".trycloudflare.com") == true
        let dec = decoder
        return AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    var req = URLRequest(url: url)
                    req.httpMethod = usePost ? "POST" : "GET"
                    req.setValue("Bearer \(bearer)", forHTTPHeaderField: "Authorization")
                    req.setValue("text/event-stream", forHTTPHeaderField: "Accept")
                    req.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
                    if usePost {
                        req.httpBody = Data("{}".utf8)
                        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
                    }
                    let cfg = URLSessionConfiguration.ephemeral
                    cfg.timeoutIntervalForRequest = 300
                    cfg.timeoutIntervalForResource = 3600
                    let session = URLSession(configuration: cfg)
                    defer { session.invalidateAndCancel() }

                    let (bytes, response) = try await session.bytes(for: req)
                    guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                        let code = (response as? HTTPURLResponse)?.statusCode ?? 0
                        throw HollowAPIError.server(status: code, message: "SSE stream rejected (HTTP \(code))")
                    }
                    var dataLines: [String] = []
                    for try await line in bytes.lines {
                        if line.hasPrefix("data:") {
                            let payload = String(line.dropFirst(5)).trimmingCharacters(in: .whitespaces)
                            dataLines.append(payload)
                        } else if line.isEmpty, !dataLines.isEmpty {
                            let joined = dataLines.joined(separator: "\n")
                            dataLines.removeAll(keepingCapacity: true)
                            if let data = joined.data(using: .utf8),
                               let event = try? dec.decode(AgentSSEEvent.self, from: data) {
                                continuation.yield(event)
                            }
                        }
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    // MARK: Encrypted Autofill Vault (Cards & Presets)
    func listAutofillPresets() async throws -> [AutofillPreset] { try await send("/autofill/presets", "GET") }
    func createAutofillPreset(_ input: AutofillPresetInput) async throws -> AutofillPreset {
        try await send("/autofill/presets", "POST", body: encoder.encode(input))
    }
    func deleteAutofillPreset(id: String) async throws { _ = try await raw("/autofill/presets/\(id)", "DELETE") }
    func listPendingFillApprovals() async throws -> [PendingFillApproval] { try await send("/autofill/approvals", "GET") }
    func approveFill(id: String, body: ApproveFillRequest) async throws -> ExecuteFillResult {
        try await send("/autofill/approvals/\(id)/approve", "POST", body: encoder.encode(body))
    }
    func rejectFill(id: String, body: RejectFillRequest) async throws -> AutofillReceipt {
        try await send("/autofill/approvals/\(id)/reject", "POST", body: encoder.encode(body))
    }
    func listAutofillReceipts(limit: Int = 25) async throws -> [AutofillReceipt] {
        try await send("/autofill/receipts?limit=\(limit)", "GET")
    }

    // MARK: Routines, Playbooks, Schedules & Fleet Batches
    func listRecipes() async throws -> [AgentRecipe] { try await send("/agent/recipes", "GET") }
    func upsertRecipe(_ input: AgentRecipeInput) async throws -> AgentRecipe {
        try await send("/agent/recipes", "POST", body: encoder.encode(input))
    }
    func deleteRecipe(id: String) async throws { _ = try await raw("/agent/recipes/\(id)", "DELETE") }

    func listPlaybooks() async throws -> [PlaybookSummary] { try await send("/playbooks", "GET") }
    private struct RunPlaybookBody: Encodable { let params: [String: String] }
    func runPlaybook(profileId: String, playbookId: String, params: [String: String] = [:]) async throws -> PlaybookRunResult {
        try await send("/profiles/\(profileId)/playbooks/\(playbookId)/run", "POST", body: encoder.encode(RunPlaybookBody(params: params)), long: true)
    }

    func listSchedules() async throws -> [ScheduleEntry] { try await send("/agent/schedules", "GET") }
    func createSchedule(_ input: ScheduleInput) async throws -> ScheduleEntry {
        try await send("/agent/schedules", "POST", body: encoder.encode(input))
    }
    private struct ActiveBody: Encodable { let active: Bool }
    func setScheduleActive(id: String, active: Bool) async throws -> ScheduleEntry {
        try await send("/agent/schedules/\(id)/active", "PUT", body: encoder.encode(ActiveBody(active: active)))
    }
    func deleteSchedule(id: String) async throws { _ = try await raw("/agent/schedules/\(id)", "DELETE") }

    func listBatches() async throws -> [FleetBatch] { try await send("/batches", "GET") }
    func cancelBatch(id: String) async throws { _ = try await raw("/batches/\(id)/cancel", "POST") }

    // MARK: 8-Pillar Cognitive Memory, Skills, Watchers & Multi-Agent Team Runs
    func cognitiveOverview() async throws -> CognitiveOverview { try await send("/agent/cognitive/overview", "GET") }
    func consolidateMemory() async throws -> SleepConsolidateResponse {
        try await send("/agent/memory/consolidate", "POST", long: true)
    }
    func listSkills() async throws -> [LearnedSkill] { try await send("/agent/skills", "GET") }
    private struct PruneReply: Decodable { let pruned: Int }
    func pruneSkills() async throws -> Int {
        let r: PruneReply = try await send("/agent/skills/prune", "POST")
        return r.pruned
    }
    func deleteSkill(id: String) async throws { _ = try await raw("/agent/skills/\(id)", "DELETE") }

    func listTriggers() async throws -> [ProactiveTrigger] { try await send("/agent/proactive/triggers", "GET") }
    func upsertTrigger(_ input: ProactiveTriggerInput) async throws -> ProactiveTrigger {
        try await send("/agent/proactive/triggers", "POST", body: encoder.encode(input))
    }
    func deleteTrigger(id: String) async throws { _ = try await raw("/agent/proactive/triggers/\(id)", "DELETE") }
    private struct BudgetBody: Encodable { let dailyCap: Int }
    func setDailyInitiativeCap(_ cap: Int) async throws -> InitiativeBudgetSnapshot {
        try await send("/agent/proactive/budget", "PUT", body: encoder.encode(BudgetBody(dailyCap: cap)))
    }

    func listOrchestrations() async throws -> [OrchestrationRun] { try await send("/agent/orchestrate", "GET") }
    func getOrchestrationDetail(id: String) async throws -> OrchestrationDetail { try await send("/agent/orchestrate/\(id)", "GET") }
    func startOrchestration(_ req: OrchestrateRequest) async throws -> OrchestrationDetail {
        try await send("/agent/orchestrate", "POST", body: encoder.encode(req), long: true)
    }
    func cancelOrchestration(id: String) async throws -> OrchestrationDetail {
        try await send("/agent/orchestrate/\(id)/cancel", "POST")
    }
    func steerOrchestration(id: String, note: String) async throws -> OrchestrationDetail {
        try await send("/agent/orchestrate/\(id)/steer", "POST", body: encoder.encode(SteerOrchestrationRequest(note: note)))
    }
    func deleteOrchestration(id: String) async throws {
        _ = try await raw("/agent/orchestrate/\(id)", "DELETE")
    }
    func listAgentActivity(limit: Int = 120) async throws -> [AgentActivityItem] {
        try await send("/agent/activity?limit=\(limit)", "GET")
    }
    func listScheduleRuns(id: String) async throws -> [ScheduleRunItem] {
        struct RunsEnvelope: Decodable { var runs: [ScheduleRunItem] }
        let data = try await raw("/agent/schedules/\(id)/runs", "GET")
        if let env = try? decoder.decode(RunsEnvelope.self, from: data) { return env.runs }
        return try decoder.decode([ScheduleRunItem].self, from: data)
    }
    private struct FireTriggerBody: Encodable { let triggerId: String }
    func fireTriggerNow(id: String) async throws -> ProactiveFireResponse {
        try await send("/agent/proactive/events", "POST", body: encoder.encode(FireTriggerBody(triggerId: id)))
    }

    // MARK: Transport

    /// Safely joins a relative API path onto `baseURL` without producing double slashes on HTTPS tunnels.
    func endpointURL(_ path: String) -> URL {
        let trimmedBase = baseURL.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let normalizedPath = path.hasPrefix("/") ? path : "/\(path)"
        return URL(string: trimmedBase + normalizedPath) ?? baseURL.appending(path: normalizedPath)
    }

    private func send<T: Decodable>(_ path: String, _ method: String, body: Data? = nil, long: Bool = false) async throws -> T {
        let data = try await raw(path, method, body: body, long: long)
        do {
            return try decoder.decode(T.self, from: data)
        } catch {
            throw HollowAPIError.transport("Could not read the server's reply: \(error.localizedDescription)")
        }
    }

    private func raw(_ path: String, _ method: String, body: Data? = nil, long: Bool = false) async throws -> Data {
        var request = URLRequest(url: endpointURL(path))
        request.httpMethod = method
        if let body {
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        if let idempotencyKey, method != "GET" {
            request.setValue(idempotencyKey, forHTTPHeaderField: "Idempotency-Key")
        }

        let data: Data
        let status: Int
        do {
            let (d, response) = try await (long ? Self.longSession : Self.session).data(for: request)
            guard let http = response as? HTTPURLResponse else {
                throw HollowAPIError.transport("The server replied in a form this app cannot read.")
            }
            data = d
            status = http.statusCode
        } catch let error as HollowAPIError {
            throw error
        } catch {
            throw HollowAPIError.unreachable("Could not reach the server: \(error.localizedDescription)")
        }
        guard (200..<300).contains(status) else {
            throw HollowAPIError.from(status: status, body: try? decoder.decode(ServerErrorBody.self, from: data))
        }
        return data
    }
}
