import Foundation
import Testing
@testable import Hollow

struct HollowTests {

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

    @Test("PairingPayload parses hollow://pair HTTPS tunnel URI")
    func parsesPairingURI() throws {
        let uri = "hollow://pair?v=1&url=https%3A%2F%2Famber-falcon-92.trycloudflare.com&token=hlw_tok_abc123&host=Studio%20Mac"
        let parsed = try #require(PairingPayload.parse(uri))
        #expect(parsed.baseURL == "https://amber-falcon-92.trycloudflare.com")
        #expect(parsed.token == "hlw_tok_abc123")
        #expect(parsed.hostName == "Studio Mac")
    }

    @Test("APIClient endpointURL joins paths cleanly without double slashes")
    func joinsEndpointURLs() {
        let client = APIClient(baseURL: URL(string: "https://amber-falcon-92.trycloudflare.com/")!, token: "hlw_tok_test")
        #expect(client.endpointURL("/profiles").absoluteString == "https://amber-falcon-92.trycloudflare.com/profiles")
        #expect(client.endpointURL("autofill/approvals").absoluteString == "https://amber-falcon-92.trycloudflare.com/autofill/approvals")
    }

    @Test("CoherenceReport normalizes both 0..100 server scores and 0..1 unit scores")
    func normalizesCoherenceScoreScale() throws {
        let serverJSON = """
        {
          "score": 89.0,
          "band": "ready",
          "gates": [],
          "audit_findings": [],
          "short_report": "All 10 gates passing"
        }
        """
        let report = try decoder.decode(CoherenceReport.self, from: Data(serverJSON.utf8))
        #expect(report.scorePercent == 89)
        #expect(abs(report.scoreUnit - 0.89) < 0.001)
        #expect(CoherenceReport.normalizePercent(0.84) == 84)
        #expect(CoherenceReport.normalizePercent(14.0) == 14)
    }

    @Test("SiteCredential encodes site field matching hollow-api wire contract")
    func encodesSiteCredentialWireKey() throws {
        let cred = SiteCredential(site: "https://example.com", username: "alex", password: "secret")
        let data = try encoder.encode(cred)
        let text = String(decoding: data, as: UTF8.self)
        #expect(text.contains("\"site\":\"https:\\/\\/example.com\"") || text.contains("\"site\":\"https://example.com\""))
        #expect(!text.contains("\"domain\""))
    }

    @Test("PendingFillApproval decodes blind card fill payload cleanly")
    func decodesPendingFillApproval() throws {
        let json = """
        {
          "id": "app-1",
          "nonce": "deadbeef",
          "preset_id": "p-1",
          "preset_alias": "work_visa",
          "preset_kind": "card",
          "preset_label": "Work Visa",
          "preset_summary": "Visa •••• 4242 (12/30)",
          "tier": 2,
          "origin": "http://127.0.0.1:8787",
          "visible_total": "$49.00",
          "currency": "USD",
          "dom_form_hash": "hash123",
          "fields": [
            {
              "field_key": "card_number",
              "label": "Card number",
              "selector": "input[name='cardNumber']",
              "required": true,
              "masked_preview": "•••• 4242",
              "selected_by_default": true
            }
          ],
          "guardrails": [
            {
              "code": "spend_cap_ok",
              "severity": "ok",
              "message": "Within spend cap"
            }
          ],
          "hard_blocked": false,
          "non_submit_enforced": true,
          "created_at": "2026-12-02T00:00:00Z",
          "expires_at": "2026-12-02T00:01:30Z"
        }
        """
        let approval = try decoder.decode(PendingFillApproval.self, from: Data(json.utf8))
        #expect(approval.presetLabel == "Work Visa")
        #expect(approval.nonSubmitEnforced)
        #expect(!approval.hardBlocked)
        #expect(approval.fields.first?.fieldKey == "card_number")
    }

    @Test("TransportKind classifies Cloudflare, Tailscale, HTTPS, and local URLs")
    func classifiesTransportKinds() {
        #expect(TransportKind.detect(from: "https://amber-falcon-92.trycloudflare.com") == .cloudflareTunnel)
        #expect(TransportKind.detect(from: "https://studio-mac.tailnet.ts.net") == .tailscaleHttps)
        #expect(TransportKind.detect(from: "https://hollow.example.com") == .httpsTunnel)
        #expect(TransportKind.detect(from: "http://127.0.0.1:8787") == .localHttp)
        #expect(TransportKind.detect(from: "https://amber-falcon-92.trycloudflare.com").isEncrypted)
    }

    @Test("ViewportFrame and AgentSSEEvent decode hollow-api snake_case payloads")
    func decodesViewportFrameAndSSEEvent() throws {
        let frameJSON = """
        {
          "profile_id": "prof-1",
          "target_id": "t-1",
          "url": "https://example.com/checkout",
          "title": "Checkout",
          "mime_type": "image/jpeg",
          "image_base64": "AAAA",
          "width": 1280,
          "height": 800,
          "captured_at": "2026-12-02T05:00:00Z"
        }
        """
        let frame = try decoder.decode(ViewportFrame.self, from: Data(frameJSON.utf8))
        #expect(frame.profileId == "prof-1")
        #expect(frame.width == 1280)

        let sseJSON = """
        {
          "seq": 4,
          "task_id": "task-1",
          "kind": "human_gate",
          "state": "awaiting_human",
          "step_index": 3,
          "detail": "Approve encrypted fill",
          "timestamp": "2026-12-02T05:00:01Z"
        }
        """
        let evt = try decoder.decode(AgentSSEEvent.self, from: Data(sseJSON.utf8))
        #expect(evt.kind == "human_gate")
        #expect(evt.stepIndex == 3)
    }

    @Test("HollowPairing parses both Mac Desktop QR links and Rork proxy QR links")
    func parsesHollowPairingLinksAndProxyLines() throws {
        let macLink = "hollow://pair?origin=https%3A%2F%2Famber-falcon-92.trycloudflare.com&token=hlw_tok_mac&label=Studio%20Mac"
        let mac = try #require(HollowPairing.parse(macLink))
        #expect(mac.server == "https://amber-falcon-92.trycloudflare.com")
        #expect(mac.token == "hlw_tok_mac")
        #expect(mac.label == "Studio Mac")
        #expect(mac.proxies.isEmpty)

        let rorkLink = "hollow://pair?v=1&server=http%3A%2F%2F192.168.1.20%3A8787&token=hlw_tok_lan&proxy=socks5%3A%2F%2Fuser%3Apass%40de.provider.com%3A1080&proxy=gate.provider.com%3A8000%3Au2%3Ap%3A2"
        let rork = try #require(HollowPairing.parse(rorkLink))
        #expect(rork.server == "http://192.168.1.20:8787")
        #expect(rork.proxies.count == 2)
        #expect(rork.proxies[0] == ParsedProxy(kind: .socks5, host: "de.provider.com", port: 1080, username: "user", password: "pass"))
        #expect(rork.proxies[1] == ParsedProxy(kind: nil, host: "gate.provider.com", port: 8000, username: "u2", password: "p:2"))

        let rawProxy = try #require(HollowPairing.parse("185.199.108.1:9000:alice:s3cr3t"))
        #expect(rawProxy.server == nil)
        #expect(rawProxy.proxies == [ParsedProxy(kind: nil, host: "185.199.108.1", port: 9000, username: "alice", password: "s3cr3t")])
    }

    @Test("PhoneBrowserEngine isolates WKWebsiteDataStore identifiers per scope and profile")
    @MainActor
    func isolatesPhoneDataStoreIdentifiers() {
        let a = PhoneBrowserEngine.storeIdentifier(profileId: "prof-1", scope: "https://mac-a.trycloudflare.com")
        let a2 = PhoneBrowserEngine.storeIdentifier(profileId: "prof-1", scope: "https://mac-a.trycloudflare.com")
        let b = PhoneBrowserEngine.storeIdentifier(profileId: "prof-2", scope: "https://mac-a.trycloudflare.com")
        let c = PhoneBrowserEngine.storeIdentifier(profileId: "prof-1", scope: "https://mac-b.trycloudflare.com")
        #expect(a == a2)
        #expect(a != b)
        #expect(a != c)
    }

    @Test("AgentTaskSpec encodes auto_approve and AgentTaskView decodes pending_approval, ledger, and plan_dag")
    func decodesAutoApproveAndCognitiveTaskFields() throws {
        let spec = AgentTaskSpec(
            task: "Sign in and export invoices",
            url: "https://billing.example.com",
            maxSteps: 30,
            credentials: [],
            idempotencyKey: "idem-1",
            requireActionApproval: false,
            autoApprove: true,
            closureTier: "auto"
        )
        let encoded = String(decoding: try encoder.encode(spec), as: UTF8.self)
        #expect(encoded.contains("\"auto_approve\":true"))

        let taskJSON = """
        {
          "id": "task-auto-1",
          "profile_id": "prof-au",
          "state": "awaiting_human",
          "task": "Submit deposit form",
          "steps": [],
          "auto_approve": true,
          "pending_approval": {
            "risk": "submit",
            "label": "Click Sign In",
            "url": "https://example.com/login"
          },
          "matched_skills": ["Login Flow"],
          "plan_dag": [
            { "id": "s1", "title": "Open login", "status": "done", "depends_on": [] },
            { "id": "s2", "title": "Submit form", "status": "in_progress", "depends_on": ["s1"] }
          ],
          "ledger": {
            "done": ["Verified AU exit IP"],
            "blocked": [],
            "next": ["Submit sign-in"],
            "open_questions": []
          },
          "created_at": "2026-12-03T03:00:00Z",
          "updated_at": "2026-12-03T03:01:00Z"
        }
        """
        let decoded = try decoder.decode(AgentTaskView.self, from: Data(taskJSON.utf8))
        #expect(decoded.autoApprove == true)
        #expect(decoded.pendingApproval?.label == "Click Sign In")
        #expect(decoded.matchedSkills == ["Login Flow"])
        #expect(decoded.planDag.count == 2)
        #expect(decoded.ledger?.done == ["Verified AU exit IP"])
    }

    @Test("CognitiveOverview and OrchestrationRun decode v17 cognitive wire contracts")
    func decodesCognitiveOverviewAndOrchestration() throws {
        let cogJSON = """
        {
          "memory_tiers": {
            "episodic_count": 12,
            "semantic_count": 5,
            "procedural_count": 3,
            "unconsolidated_episodes": 2
          },
          "active_skills_count": 3,
          "enabled_triggers_count": 1,
          "initiative_budget": {
            "day_utc": "2026-12-03",
            "actions_used": 2,
            "daily_cap": 12
          },
          "active_orchestrations_count": 1,
          "resumable_checkpoints_count": 4
        }
        """
        let cog = try decoder.decode(CognitiveOverview.self, from: Data(cogJSON.utf8))
        #expect(cog.memoryTiers.episodicCount == 12)
        #expect(cog.activeSkillsCount == 3)
        #expect(cog.initiativeBudget.dailyCap == 12)

        let orchJSON = """
        {
          "id": "orch-1",
          "profile_id": "prof-au",
          "goal": "Compare provider rates",
          "state": "running",
          "iterations_used": 2,
          "max_iterations": 3
        }
        """
        let run = try decoder.decode(OrchestrationRun.self, from: Data(orchJSON.utf8))
        #expect(run.isLive)
        #expect(run.iterationsUsed == 2)
    }

    @Test("MailboxCrypto and PairingSelfTest match docs/mailbox-vectors.json and docs/pairing-vectors.json")
    func mailboxAndPairingGoldenSelfTestsPass() {
        #expect(MailboxCrypto.selfTestPassed == true)
        let failures = PairingSelfTest.run()
        #expect(failures.isEmpty, "PairingSelfTest failures: \(failures)")
    }
}
