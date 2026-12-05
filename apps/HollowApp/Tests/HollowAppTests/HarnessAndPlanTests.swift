//
//  HarnessAndPlanTests.swift
//  HollowAppTests
//
//  Phase 5 unit and SwiftUI snapshot tests for `HarnessSettingsCard`,
//  `GrokPlanApprovalCard`, and `AgentNeedsYouCard` across Dark & Light modes.
//

import AppKit
import Foundation
import SwiftUI
import Testing

@testable import HollowApp

@MainActor
private func renderTestView<V: View>(
    _ view: V,
    width: CGFloat = 760,
    height: CGFloat = 480,
    scheme: ColorScheme = .dark
) throws -> NSImage {
    let appearanceName: NSAppearance.Name = scheme == .dark ? .darkAqua : .aqua
    let appearance = try #require(NSAppearance(named: appearanceName))
    let framed = view
        .environment(\.colorScheme, scheme)
        .frame(width: width, height: height, alignment: .topLeading)
        .background(Palette.void)
    var rendered: NSImage?
    appearance.performAsCurrentDrawingAppearance {
        let renderer = ImageRenderer(content: framed)
        renderer.proposedSize = ProposedViewSize(width: width, height: height)
        renderer.scale = 2.0
        rendered = renderer.nsImage
    }
    return try #require(rendered)
}

@Suite("Harness Settings")
@MainActor
struct HarnessSettingsTests {
    @Test("ProfileHarness and ExternalAcpPreset round-trip server snake_case wire values")
    func harnessPoliciesAndPresetsRoundTrip() throws {
        let decoder = HollowWireCoding.makeDecoder()
        let encoder = HollowWireCoding.makeEncoder()

        let policies = try decoder.decode(
            [ProfileHarness].self,
            from: Data(#"["vendored","grok_strict","external_acp","minimal_builtin"]"#.utf8)
        )
        #expect(policies == [.vendored, .grokStrict, .externalAcp, .minimalBuiltin])

        let presets = try decoder.decode(
            [ExternalAcpPreset].self,
            from: Data(#"["claude","codex","opencode","custom"]"#.utf8)
        )
        #expect(presets == [.claude, .codex, .opencode, .custom])

        var settings = BrowserSettings.default
        settings.harness = .grokStrict
        let encoded = String(decoding: try encoder.encode(settings), as: UTF8.self)
        #expect(encoded.contains(#""harness":"grok_strict""#))
        let back = try decoder.decode(BrowserSettings.self, from: Data(encoded.utf8))
        #expect(back.harness == .grokStrict)

        let statusJSON = """
        {
          "installed": true,
          "verified": true,
          "source": "bundled",
          "version": "1.0.100",
          "binary_path": "/Applications/Hollow.app/Contents/Resources/grok",
          "sha256": "1646c361f0f691eeb41b72621c929c86ad3926bf71caa3e2163ea0883ad53960",
          "external_acp_available": ["claude", "codex", "opencode"],
          "active_tier": "tier1_grok_build",
          "grok_auth": {
            "signed_in": true,
            "state": "signed_in",
            "account_label": "a***@x.ai"
          }
        }
        """
        let status = try decoder.decode(HarnessStatusViewModel.self, from: Data(statusJSON.utf8))
        #expect(status.badgeText == "Grok Build v1.0.100 Verified")
        #expect(status.externalAcpAvailable == ["claude", "codex", "opencode"])
        #expect(status.grokAuth?.signedIn == true)
        #expect(status.grokAuth?.accountLabel == "a***@x.ai")
    }

    @Test("HarnessSettingsCard renders in Dark and Light appearances")
    func harnessSettingsCardRendersInDarkAndLight() throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-harness-card-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let model = AppModel(server: ServerController(dataRoot: root), useSystemKeychain: false)
        model.seedPreviewState(
            profiles: [],
            agentConfig: AgentConfigView(
                baseUrl: "https://api.x.ai/v1",
                model: "grok-4-latest",
                hasApiKey: true,
                endpoints: [
                    LocalEndpointView(
                        id: "ep-xai",
                        name: "xAI Grok",
                        baseUrl: "https://api.x.ai/v1",
                        model: "grok-4-latest",
                        hasApiKey: true
                    )
                ],
                activeEndpointId: "ep-xai",
                defaultHarness: .vendored,
                externalAcpPreset: .claude
            ),
            harnessStatus: HarnessStatusViewModel(
                installed: true,
                verified: true,
                source: "bundled",
                version: "1.0.100",
                externalAcpAvailable: ["claude", "codex"],
                activeTier: "tier1_grok_build"
            ),
            simulateRunningServer: true
        )

        for scheme in [ColorScheme.dark, .light] {
            let img = try renderTestView(
                HarnessSettingsCard(model: model, includeBYOMProviderCard: true).padding(20),
                width: 800,
                height: 620,
                scheme: scheme
            )
            #expect(img.size.width == 800)
            #expect(img.size.height == 620)
        }
    }
}

@Suite("Plan Approval & Needs You Cards")
@MainActor
struct PlanApprovalCardTests {
    @Test("GrokPlanApprovalCard and AgentNeedsYouCard render in Dark and Light appearances")
    func planApprovalAndFailoverCardsRender() throws {
        let root = FileManager.default.temporaryDirectory
            .appending(path: "hollow-plan-card-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let model = AppModel(server: ServerController(dataRoot: root), useSystemKeychain: false)
        let steps = [
            HarnessPlanStepModel(index: 1, title: "Open billing statements tab", status: "proposed"),
            HarnessPlanStepModel(index: 2, title: "Extract Q4 invoice totals into table", status: "proposed"),
        ]

        for scheme in [ColorScheme.dark, .light] {
            let planImg = try renderTestView(
                GrokPlanApprovalCard(
                    taskId: "t-plan",
                    taskGoal: "Export Q4 invoices",
                    proposedSteps: steps,
                    onApprove: { _ in },
                    onCancel: {}
                )
                .padding(20),
                width: 720,
                height: 300,
                scheme: scheme
            )
            #expect(planImg.size.width == 720)

            var failoverTask = AgentTaskView(
                id: "t-failover",
                profileId: "p-1",
                state: "awaiting_human",
                task: "Complete order checkout",
                steps: [],
                result: nil,
                error: nil,
                humanGate: HumanGateModel(
                    kind: "failover_resume_confirmation",
                    reason: "Step #1 click @e4 (Place Order) executed before Tier 1 exited.",
                    observedUrl: "https://shop.example.com/checkout",
                    triggeredAt: "2026-12-05T00:00:00Z",
                    leaseExpiresAt: "2026-12-05T00:15:00Z",
                    timeoutPolicy: "detach_keep_browser"
                ),
                proofResults: nil,
                createdAt: "2026-12-05T00:00:00Z",
                updatedAt: "2026-12-05T00:01:00Z"
            )
            failoverTask.activeHarnessTier = "tier3_minimal_builtin"

            let gateImg = try renderTestView(
                AgentNeedsYouCard(model: model, task: failoverTask).padding(20),
                width: 720,
                height: 280,
                scheme: scheme
            )
            #expect(gateImg.size.width == 720)
        }
    }

    @Test("ResumeTaskBody encodes edited_plan_steps in snake_case")
    func resumeTaskBodyEncodesEditedPlanSteps() throws {
        let encoder = HollowWireCoding.makeEncoder()
        let body = ResumeTaskBody(
            operatorNote: "Proceed carefully",
            editedPlanSteps: ["Step 1: Observe", "Step 2: Extract table"]
        )
        let raw = String(decoding: try encoder.encode(body), as: UTF8.self)
        #expect(raw.contains(#""edited_plan_steps":["#))
        #expect(raw.contains(#""operator_note":"Proceed carefully""#))
    }

    @Test("AgentTaskView decodes cancel reply with MCP step records")
    func agentTaskViewDecodesCancelReplyWithMcpSteps() throws {
        let decoder = HollowWireCoding.makeDecoder()
        let replyJSON = """
        {
          "id": "03f99b1c-7579-40df-a5ae-445e6e23e3f3",
          "profile_id": "12627bac-555f-409b-8d02-5a83c183d142",
          "state": "cancelled",
          "task": "Open dashboard",
          "max_steps": 15,
          "steps": [
            {
              "index": 1,
              "action": { "kind": "step", "label": "use_tool" },
              "outcome": "use_tool (completed)",
              "label": "use_tool",
              "elapsed_ms": 27,
              "duration_ms": 27
            },
            {
              "index": 2,
              "action": { "action": "session_act", "kind": "step", "label": "session_act" },
              "outcome": "session_act (completed)",
              "label": "session_act",
              "elapsed_ms": 180
            }
          ],
          "error": "Cancelled by operator",
          "usage": {
            "prompt_tokens": 1200,
            "completion_tokens": 18,
            "total_tokens": 1218,
            "estimated_cost_usd": 0.001
          },
          "auto_approve": true,
          "headless": false,
          "active_harness_tier": "tier1_grok_build",
          "created_at": "2026-12-05T04:49:06.658159Z",
          "updated_at": "2026-12-05T04:49:12.000000Z"
        }
        """
        let task = try decoder.decode(AgentTaskView.self, from: Data(replyJSON.utf8))
        #expect(task.state == "cancelled")
        #expect(task.steps.count == 2)
        #expect(task.steps[0].action.action == "use_tool")
        #expect(task.steps[0].plainTitle == "use_tool")
        #expect(task.steps[1].action.action == "session_act")
    }

    @Test("Card Layer G8-G10 models decode metadata and transaction outcomes")
    func cardLayerModelsDecodeWirePayloads() throws {
        let decoder = HollowWireCoding.makeDecoder()
        let presetJSON = """
        {
          "id": "b77b5472-5eb7-41b3-b97d-2f4be0e91111",
          "kind": "card",
          "alias": "corp-visa",
          "handle": "{{card:corp-visa}}",
          "tier": 2,
          "label": "Corp Visa",
          "profile_id": "1d6f832f-2e63-41c4-893c-7158af6ca8f6",
          "country_code": "AU",
          "metadata": {
            "card_brand": "visa",
            "last4": "4242",
            "exp_month": 11,
            "exp_year": 2029,
            "billing_country": "AU",
            "billing_region": "NSW",
            "billing_city": "Sydney",
            "bin_prefix": "424242",
            "issuer_country": "AU",
            "card_status": "cooldown",
            "cooldown_until": "2026-12-05T18:30:00Z",
            "allowed_currencies": ["AUD", "USD"],
            "allowed_merchants": ["checkout.example"],
            "require_known_psp_iframe": true
          },
          "created_at": "2026-12-05T07:00:00Z",
          "updated_at": "2026-12-05T07:05:00Z"
        }
        """
        let preset = try decoder.decode(AutofillPresetViewModel.self, from: Data(presetJSON.utf8))
        #expect(preset.metadata.billingCountry == "AU")
        #expect(preset.metadata.billingRegion == "NSW")
        #expect(preset.metadata.binPrefix == "424242")
        #expect(preset.metadata.cardStatus == "cooldown")

        let txJSON = """
        {
          "transaction": {
            "id": "c88c5472-5eb7-41b3-b97d-2f4be0e92222",
            "card_preset_id": "b77b5472-5eb7-41b3-b97d-2f4be0e91111",
            "card_alias": "corp-visa",
            "card_label": "Corp Visa",
            "card_last4": "4242",
            "profile_id": "1d6f832f-2e63-41c4-893c-7158af6ca8f6",
            "merchant_origin": "https://checkout.example",
            "amount_cents": 1999,
            "currency": "AUD",
            "outcome": "approved",
            "three_ds_status": "challenge_passed",
            "fill_to_submit_ms": 4200,
            "submitted_by_human": true,
            "egress_country": "AU",
            "billing_country": "AU",
            "created_at": "2026-12-05T07:06:00Z"
          },
          "velocity": {
            "total_transactions": 1,
            "attempts_15m": 1,
            "attempts_1h": 1,
            "attempts_24h": 1,
            "declines_1h": 0,
            "declines_24h": 0,
            "consecutive_declines": 0,
            "hard_decline_seen": false,
            "in_cooldown": false,
            "last_outcome": "approved",
            "last_three_ds_status": "challenge_passed",
            "last_fill_to_submit_ms": 4200
          },
          "card_status": "ready"
        }
        """
        let outcome = try decoder.decode(CardTransactionOutcomeModel.self, from: Data(txJSON.utf8))
        #expect(outcome.cardStatus == "ready")
        #expect(outcome.transaction.threeDsStatus == "challenge_passed")
        #expect(outcome.transaction.merchantOrigin == "https://checkout.example")
        #expect(outcome.velocity.lastFillToSubmitMs == 4200)
    }
}
