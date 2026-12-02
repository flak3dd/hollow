import Foundation
import XCTest
@testable import HollowKit

final class HollowKitTests: XCTestCase {
    func testPairingPayloadURIRoundTrip() {
        let original = CompanionPairingPayload(
            v: 1,
            baseUrl: "https://mac-studio.tailnet.ts.net:8788",
            token: "hlw_tok_0123456789abcdef",
            hostName: "Hayden's Mac Studio",
            certSha256: "aabbccddeeff00112233445566778899",
            expiresAt: "2026-12-02T09:00:00Z"
        )
        let uri = original.toPairingURI()
        XCTAssertTrue(uri.hasPrefix("hollow://pair?"))

        let parsed = CompanionPairingPayload.parse(uri)
        XCTAssertEqual(parsed, original)
    }

    func testPairingPayloadJSONParse() {
        let json = """
        {
          "v": 1,
          "base_url": "https://192.168.1.42:8788",
          "token": "hlw_tok_abc123",
          "host_name": "Studio Mac",
          "cert_sha256": "deadbeef"
        }
        """
        let parsed = CompanionPairingPayload.parse(json)
        XCTAssertEqual(parsed?.baseUrl, "https://192.168.1.42:8788")
        XCTAssertEqual(parsed?.token, "hlw_tok_abc123")
        XCTAssertEqual(parsed?.hostName, "Studio Mac")
        XCTAssertEqual(parsed?.certSha256, "deadbeef")
    }

    func testRFC6238TOTPVector() {
        // RFC 6238 Appendix B test vector: secret = "12345678901234567890" -> Base32 "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
        // At t = 59s, 8-digit SHA-1 TOTP is 94287082 (6-digit: 287082).
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
        let t59 = Date(timeIntervalSince1970: 59)
        let res8 = HollowTOTP.generate(secret: secret, at: t59, digits: 8, period: 30, algorithm: .sha1)
        XCTAssertEqual(res8?.code, "94287082")
        XCTAssertEqual(res8?.secondsRemaining, 1)

        let res6 = HollowTOTP.generate(secret: "otpauth://totp/Hollow:ops?secret=\(secret)&issuer=Hollow", at: t59, digits: 6, period: 30, algorithm: .sha1)
        XCTAssertEqual(res6?.code, "287082")
    }

    func testWAFHygieneMatchesRustClassifier() {
        XCTAssertTrue(HollowWAFHygiene.isWafCookieName("cf_clearance"))
        XCTAssertTrue(HollowWAFHygiene.isWafCookieName("__cf_bm"))
        XCTAssertTrue(HollowWAFHygiene.isWafCookieName("_abck"))
        XCTAssertTrue(HollowWAFHygiene.isWafCookieName("datadome"))
        XCTAssertTrue(HollowWAFHygiene.isWafCookieName("cf_chl_rc_ni"))
        XCTAssertTrue(HollowWAFHygiene.isWafCookieName("kp_uid_v2"))
        XCTAssertFalse(HollowWAFHygiene.isWafCookieName("session_id"))
        XCTAssertFalse(HollowWAFHygiene.isWafCookieName("auth_token"))
    }

    func testWireModelsDecodeRustSnakeCase() throws {
        let json = """
        {
          "id": "task-1",
          "profile_id": "prof-1",
          "state": "awaiting_human",
          "task": "Verify checkout",
          "steps": [
            {
              "index": 1,
              "action": { "action": "click", "reference": "pay_btn" },
              "outcome": "Paused before payment",
              "duration_ms": 320
            }
          ],
          "human_gate": {
            "kind": "checkout_approval",
            "reason": "Approve €186.15",
            "observed_url": "https://shop.eu/pay",
            "triggered_at": "2026-12-02T08:00:00Z",
            "lease_expires_at": "2026-12-02T08:10:00Z"
          },
          "created_at": "2026-12-02T08:00:00Z",
          "updated_at": "2026-12-02T08:01:00Z"
        }
        """
        let task = try HollowWireCoding.makeDecoder().decode(HollowAgentTask.self, from: Data(json.utf8))
        XCTAssertTrue(task.isAwaitingHuman)
        XCTAssertEqual(task.humanGate?.kind, "checkout_approval")
        XCTAssertEqual(task.steps.first?.durationMs, 320)
    }

    func testDemoWorkspaceAutoFixClearsVeto() {
        var demo = HollowDemoSnapshot.initial()
        XCTAssertEqual(demo.coherenceByProfile["prof-frankfurt-03"]?.band, .veto)
        let fix = demo.applyAutoFix(profileId: "prof-frankfurt-03")
        XCTAssertNotNil(fix)
        XCTAssertEqual(fix?.afterScore, 89)
        XCTAssertEqual(demo.coherenceByProfile["prof-frankfurt-03"]?.band, .ready)
    }

    func testHttpsTunnelTransportDetectionAndEndpointJoining() {
        let cfHost = PairedHost(name: "Studio Mac", baseUrl: "https://amber-falcon-92.trycloudflare.com")
        XCTAssertEqual(cfHost.transportKind, .cloudflareTunnel)
        XCTAssertTrue(cfHost.transportKind.isEncrypted)

        let tsHost = PairedHost(name: "Workstation", baseUrl: "https://win-rig.tailnet.ts.net")
        XCTAssertEqual(tsHost.transportKind, .tailscaleHttps)

        let customHost = PairedHost(name: "Custom", baseUrl: "https://hollow.example.com")
        XCTAssertEqual(customHost.transportKind, .httpsTunnel)

        let client = HollowCompanionClient(baseURL: URL(string: "https://amber-falcon-92.trycloudflare.com/")!, token: "hlw_tok_test")
        XCTAssertEqual(client.endpointURL("/profiles").absoluteString, "https://amber-falcon-92.trycloudflare.com/profiles")
        XCTAssertEqual(client.endpointURL("agent/events").absoluteString, "https://amber-falcon-92.trycloudflare.com/agent/events")
    }

    func testAutofillApprovalAndReceiptDecodeCleanly() throws {
        let json = """
        {
          "id": "app-99",
          "nonce": "cafebabe",
          "preset_id": "preset-1",
          "preset_alias": "work_visa",
          "preset_kind": "card",
          "preset_label": "Work Visa",
          "preset_summary": "Visa •••• 4242 (12/30)",
          "tier": 2,
          "origin": "http://127.0.0.1:8787",
          "visible_total": "$49.00",
          "currency": "USD",
          "dom_form_hash": "0123456789abcdef",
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
        let approval = try HollowWireCoding.makeDecoder().decode(
            HollowPendingFillApproval.self,
            from: Data(json.utf8)
        )
        XCTAssertEqual(approval.presetLabel, "Work Visa")
        XCTAssertTrue(approval.nonSubmitEnforced)
        XCTAssertFalse(approval.hardBlocked)
        XCTAssertEqual(approval.fields.first?.fieldKey, "card_number")
    }
}
