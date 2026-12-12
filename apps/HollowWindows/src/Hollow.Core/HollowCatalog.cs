using System.Text.Json.Nodes;

namespace Hollow.Core;

public sealed record HollowSseEvent(
    int Seq,
    string TaskId,
    string Kind,
    string State,
    int? StepIndex,
    string? Detail,
    string Timestamp
);

public sealed record CompanionPairResult(
    string TokenId,
    string Token,
    string DeviceName,
    string BaseUrl,
    string HostName,
    string PairingUri,
    string? ExpiresAt,
    bool TunnelActive = false
);

public sealed record TunnelProviderInfo(
    string Id,
    string Label,
    bool Available,
    bool RequiresUrl,
    bool RequiresToken,
    string Detail
);

public sealed record TunnelStatusSummary(
    bool Active,
    string? Provider,
    string? PublicUrl,
    string? Host,
    int LocalPort,
    string? StartedAt,
    int? Pid,
    string? LastError,
    IReadOnlyList<TunnelProviderInfo> AvailableProviders
);

public sealed record AutofillPresetSummary(
    string Id,
    string Kind,
    string Alias,
    string Label,
    string Handle,
    int Tier,
    string? MaskedSummary,
    ulong? MaxAmountCents,
    string? CountryCode
);

public sealed record PendingFillApprovalSummary(
    string Id,
    string Nonce,
    string PresetKind,
    string PresetLabel,
    string PresetSummary,
    string Origin,
    string? VisibleTotal,
    string DomFormHash,
    bool HardBlocked,
    bool NonSubmitEnforced,
    IReadOnlyList<string> DefaultFieldKeys,
    IReadOnlyList<string> GuardrailMessages
);

public sealed record AutofillReceiptSummary(
    string Id,
    string Origin,
    string PresetLabel,
    string PresetKind,
    string ApprovalSource,
    string? VisibleTotal,
    string Status,
    int FieldCount,
    bool SubmittedByHuman,
    string CreatedAt
);

public sealed record ExecuteFillSummary(
    string ApprovalId,
    string Status,
    int FieldCount,
    bool RedactionShieldActive,
    bool PostCardClickFrozen
);

public sealed record CoherenceGateSummary(
    string Id,
    string Name,
    double Multiplier,
    string Status,
    string Summary,
    string? Remedy
);

public sealed record CleanIpAssessmentSummary(
    string Status,
    string? Ip,
    int? Score,
    string? Grade,
    string Summary,
    string? FlagsSummary,
    string? ReportUrl
);

public sealed record CoherenceAuditSummary(
    double Score,
    string Band,
    double IpNetwork,
    double TransportWire,
    double BrowserHardware,
    double StorageMaturity,
    double CrowdSimilarityPct,
    int AutoFixableCount,
    string ShortReport,
    IReadOnlyList<CoherenceGateSummary> Gates,
    CleanIpAssessmentSummary? CleanIp = null
);

public sealed record CoherenceFixSummary(
    double BeforeScore,
    double AfterScore,
    int PurgedWafTokens,
    IReadOnlyList<string> AppliedFixes,
    CoherenceAuditSummary Report
);

public sealed record TaskRecipe(
    string Id,
    string Title,
    string Subtitle,
    string Prompt,
    string? DefaultUrl,
    string ClosureTier
);

public sealed record WindowsHardwareBlueprint(
    string Id,
    string Label,
    string UserAgent,
    string WebGlVendor,
    string WebGlRenderer,
    int Cores,
    int MemoryGb,
    int ScreenWidth,
    int ScreenHeight
)
{
    public override string ToString() => Label;
}

public static class HollowCatalog
{
    public static IReadOnlyList<TaskRecipe> CuratedRecipes { get; } =
    [
        new TaskRecipe(
            "checkout-guard",
            "Checkout Guard",
            "Apply promo code, fill @vault address & pause before payment",
            "Apply coupon code SPRING15, fill shipping details from @vault:eu_checkout, verify order total, and pause at human_gate before clicking Pay.",
            "https://store.example.eu/checkout",
            "human_gate"
        ),
        new TaskRecipe(
            "portal-login-2fa",
            "Portal Login & 2FA",
            "Sign in with @vault credentials & wait for 6-digit OTP",
            "Sign into the seller console using @vault:kanto_ops credentials, pause at human_gate for 6-digit 2FA verification, and confirm the dashboard loads.",
            "https://console.example.jp/login",
            "human_gate"
        ),
        new TaskRecipe(
            "invoice-collect",
            "Monthly Invoice Collection",
            "Download Q4 PDFs and return structured tax_id totals",
            "Open Billing History, download all Q4 PDF invoices, extract invoice numbers, tax_id, and total amount as structured JSON.",
            "https://billing.example.com/invoices",
            "auto"
        ),
        new TaskRecipe(
            "storefront-qa",
            "Regional Storefront QA",
            "Verify localized currency, VAT, and stock on profile exit",
            "Load the product page, verify localized currency symbol, price, and shipping availability for this profile's geo exit, and report any mismatch.",
            "https://shop.example.com/product/flagship",
            "auto"
        )
    ];

    public static IReadOnlyList<WindowsHardwareBlueprint> WindowsBlueprints { get; } =
    [
        new WindowsHardwareBlueprint(
            "win11-rtx3060",
            "Windows 11 · NVIDIA RTX 3060 · 1920×1080 (Chrome 146)",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            "Google Inc. (NVIDIA)",
            "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            12, 16, 1920, 1080
        ),
        new WindowsHardwareBlueprint(
            "win11-rtx4070",
            "Windows 11 · NVIDIA RTX 4070 · 2560×1440 (Chrome 146)",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            "Google Inc. (NVIDIA)",
            "ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 (0x00002786) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            16, 32, 2560, 1440
        ),
        new WindowsHardwareBlueprint(
            "win11-iris-xe",
            "Windows 11 · Intel Iris Xe · 1920×1080 (Chrome 146)",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            "Google Inc. (Intel)",
            "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            8, 16, 1920, 1080
        ),
        new WindowsHardwareBlueprint(
            "win11-rx7800xt",
            "Windows 11 · AMD Radeon RX 7800 XT · 2560×1440 (Chrome 146)",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36",
            "Google Inc. (AMD)",
            "ANGLE (AMD, AMD Radeon RX 7800 XT (0x0000747E) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            16, 32, 2560, 1440
        )
    ];

    public static CleanIpAssessmentSummary? ParseCleanIp(JsonObject? obj)
    {
        if (obj is null) return null;
        int? score = null;
        if (obj["score"] is JsonValue scoreValue && scoreValue.TryGetValue<int>(out var parsed))
            score = parsed;
        return new CleanIpAssessmentSummary(
            Status: obj["status"]?.GetValue<string>() ?? "unknown",
            Ip: obj["ip"]?.GetValue<string>(),
            Score: score,
            Grade: obj["grade"]?.GetValue<string>(),
            Summary: obj["summary"]?.GetValue<string>() ?? "",
            FlagsSummary: obj["flags_summary"]?.GetValue<string>(),
            ReportUrl: obj["report_url"]?.GetValue<string>()
        );
    }

    public static CoherenceAuditSummary ParseCoherence(JsonNode? node)
    {
        if (node is not JsonObject obj)
            throw new InvalidOperationException("Invalid coherence audit payload.");
        var pillars = obj["pillars"] as JsonObject;
        var gates = new List<CoherenceGateSummary>();
        if (obj["gates"] is JsonArray gateArr)
        {
            foreach (var g in gateArr.OfType<JsonObject>())
            {
                gates.Add(new CoherenceGateSummary(
                    g["id"]?.GetValue<string>() ?? "",
                    g["name"]?.GetValue<string>() ?? "Gate",
                    g["multiplier"]?.GetValue<double>() ?? 1.0,
                    g["status"]?.GetValue<string>() ?? "pass",
                    g["summary"]?.GetValue<string>() ?? "",
                    g["remedy"]?.GetValue<string>()
                ));
            }
        }
        return new CoherenceAuditSummary(
            Score: obj["score"]?.GetValue<double>() ?? 0,
            Band: obj["band"]?.GetValue<string>() ?? "caution",
            IpNetwork: pillars?["ip_network"]?.GetValue<double>() ?? 0,
            TransportWire: pillars?["transport_wire"]?.GetValue<double>() ?? 0,
            BrowserHardware: pillars?["browser_hardware"]?.GetValue<double>() ?? 0,
            StorageMaturity: pillars?["storage_maturity"]?.GetValue<double>() ?? 0,
            CrowdSimilarityPct: obj["crowd_similarity_pct"]?.GetValue<double>() ?? 0,
            AutoFixableCount: obj["auto_fixable_count"]?.GetValue<int>() ?? 0,
            ShortReport: obj["short_report"]?.GetValue<string>() ?? "",
            Gates: gates,
            CleanIp: ParseCleanIp(obj["cleanip"] as JsonObject)
        );
    }

    public static CoherenceFixSummary ParseCoherenceFix(JsonNode? node)
    {
        if (node is not JsonObject obj)
            throw new InvalidOperationException("Invalid coherence fix payload.");
        var fixes = new List<string>();
        if (obj["applied_fixes"] is JsonArray arr)
        {
            foreach (var item in arr)
            {
                var s = item?.GetValue<string>();
                if (!string.IsNullOrWhiteSpace(s)) fixes.Add(s);
            }
        }
        return new CoherenceFixSummary(
            BeforeScore: obj["before_score"]?.GetValue<double>() ?? 0,
            AfterScore: obj["after_score"]?.GetValue<double>() ?? 0,
            PurgedWafTokens: obj["purged_waf_tokens"]?.GetValue<int>() ?? 0,
            AppliedFixes: fixes,
            Report: ParseCoherence(obj["report"])
        );
    }

    public static CompanionPairResult ParseCompanionPair(JsonNode? node)
    {
        if (node is not JsonObject obj)
            throw new InvalidOperationException("Invalid companion pair payload.");
        return new CompanionPairResult(
            TokenId: obj["token_id"]?.GetValue<string>() ?? "",
            Token: obj["token"]?.GetValue<string>() ?? "",
            DeviceName: obj["device_name"]?.GetValue<string>() ?? "iOS Device",
            BaseUrl: obj["base_url"]?.GetValue<string>() ?? "",
            HostName: obj["host_name"]?.GetValue<string>() ?? "Hollow Desktop",
            PairingUri: obj["pairing_uri"]?.GetValue<string>() ?? "",
            ExpiresAt: obj["expires_at"]?.GetValue<string>(),
            TunnelActive: obj["tunnel_active"]?.GetValue<bool>() ?? false
        );
    }

    public static TunnelStatusSummary ParseTunnelStatus(JsonNode? node)
    {
        if (node is not JsonObject obj)
            throw new InvalidOperationException("Invalid tunnel status payload.");
        var providers = new List<TunnelProviderInfo>();
        if (obj["available_providers"] is JsonArray arr)
        {
            foreach (var p in arr.OfType<JsonObject>())
            {
                providers.Add(new TunnelProviderInfo(
                    Id: p["id"]?.GetValue<string>() ?? "",
                    Label: p["label"]?.GetValue<string>() ?? "",
                    Available: p["available"]?.GetValue<bool>() ?? false,
                    RequiresUrl: p["requires_url"]?.GetValue<bool>() ?? false,
                    RequiresToken: p["requires_token"]?.GetValue<bool>() ?? false,
                    Detail: p["detail"]?.GetValue<string>() ?? ""
                ));
            }
        }
        return new TunnelStatusSummary(
            Active: obj["active"]?.GetValue<bool>() ?? false,
            Provider: obj["provider"]?.GetValue<string>(),
            PublicUrl: obj["public_url"]?.GetValue<string>(),
            Host: obj["host"]?.GetValue<string>(),
            LocalPort: obj["local_port"]?.GetValue<int>() ?? 8787,
            StartedAt: obj["started_at"]?.GetValue<string>(),
            Pid: obj["pid"]?.GetValue<int>(),
            LastError: obj["last_error"]?.GetValue<string>(),
            AvailableProviders: providers
        );
    }

    public static HollowSseEvent? TryParseSseEvent(string jsonPayload)
    {
        try
        {
            if (JsonNode.Parse(jsonPayload) is not JsonObject obj) return null;
            return new HollowSseEvent(
                Seq: obj["seq"]?.GetValue<int>() ?? 0,
                TaskId: obj["task_id"]?.GetValue<string>() ?? "",
                Kind: obj["kind"]?.GetValue<string>() ?? "",
                State: obj["state"]?.GetValue<string>() ?? "",
                StepIndex: obj["step_index"]?.GetValue<int>(),
                Detail: obj["detail"]?.GetValue<string>(),
                Timestamp: obj["timestamp"]?.GetValue<string>() ?? ""
            );
        }
        catch
        {
            return null;
        }
    }

    public static IReadOnlyList<AutofillPresetSummary> ParseAutofillPresets(JsonNode? node)
    {
        var list = new List<AutofillPresetSummary>();
        if (node is not JsonArray arr) return list;
        foreach (var obj in arr.OfType<JsonObject>())
        {
            var meta = obj["metadata"] as JsonObject;
            ulong? cap = null;
            if (meta?["max_amount_cents"] is JsonValue cv && cv.TryGetValue<ulong>(out var parsedCap))
                cap = parsedCap;
            list.Add(new AutofillPresetSummary(
                Id: obj["id"]?.GetValue<string>() ?? "",
                Kind: obj["kind"]?.GetValue<string>() ?? "",
                Alias: obj["alias"]?.GetValue<string>() ?? "",
                Label: obj["label"]?.GetValue<string>() ?? "",
                Handle: obj["handle"]?.GetValue<string>() ?? "",
                Tier: obj["tier"]?.GetValue<int>() ?? 1,
                MaskedSummary: meta?["masked_summary"]?.GetValue<string>(),
                MaxAmountCents: cap,
                CountryCode: obj["country_code"]?.GetValue<string>()
            ));
        }
        return list;
    }

    public static IReadOnlyList<PendingFillApprovalSummary> ParsePendingFillApprovals(JsonNode? node)
    {
        var list = new List<PendingFillApprovalSummary>();
        if (node is not JsonArray arr) return list;
        foreach (var obj in arr.OfType<JsonObject>())
        {
            var defaultFields = new List<string>();
            if (obj["fields"] is JsonArray fields)
            {
                foreach (var f in fields.OfType<JsonObject>())
                {
                    if (f["selected_by_default"]?.GetValue<bool>() != false)
                    {
                        var fk = f["field_key"]?.GetValue<string>();
                        if (!string.IsNullOrWhiteSpace(fk)) defaultFields.Add(fk);
                    }
                }
            }
            var guardrails = new List<string>();
            if (obj["guardrails"] is JsonArray gs)
            {
                foreach (var g in gs.OfType<JsonObject>())
                {
                    var sev = g["severity"]?.GetValue<string>() ?? "ok";
                    var msg = g["message"]?.GetValue<string>() ?? "";
                    if (!string.IsNullOrWhiteSpace(msg)) guardrails.Add($"[{sev.ToUpperInvariant()}] {msg}");
                }
            }
            list.Add(new PendingFillApprovalSummary(
                Id: obj["id"]?.GetValue<string>() ?? "",
                Nonce: obj["nonce"]?.GetValue<string>() ?? "",
                PresetKind: obj["preset_kind"]?.GetValue<string>() ?? "",
                PresetLabel: obj["preset_label"]?.GetValue<string>() ?? "",
                PresetSummary: obj["preset_summary"]?.GetValue<string>() ?? "",
                Origin: obj["origin"]?.GetValue<string>() ?? "",
                VisibleTotal: obj["visible_total"]?.GetValue<string>(),
                DomFormHash: obj["dom_form_hash"]?.GetValue<string>() ?? "",
                HardBlocked: obj["hard_blocked"]?.GetValue<bool>() ?? false,
                NonSubmitEnforced: obj["non_submit_enforced"]?.GetValue<bool>() ?? true,
                DefaultFieldKeys: defaultFields,
                GuardrailMessages: guardrails
            ));
        }
        return list;
    }

    public static IReadOnlyList<AutofillReceiptSummary> ParseAutofillReceipts(JsonNode? node)
    {
        var list = new List<AutofillReceiptSummary>();
        if (node is not JsonArray arr) return list;
        foreach (var obj in arr.OfType<JsonObject>())
        {
            var fieldCount = (obj["fields_filled"] as JsonArray)?.Count ?? 0;
            list.Add(new AutofillReceiptSummary(
                Id: obj["id"]?.GetValue<string>() ?? "",
                Origin: obj["origin"]?.GetValue<string>() ?? "",
                PresetLabel: obj["preset_label"]?.GetValue<string>() ?? "",
                PresetKind: obj["preset_kind"]?.GetValue<string>() ?? "",
                ApprovalSource: obj["approval_source"]?.GetValue<string>() ?? "",
                VisibleTotal: obj["visible_total"]?.GetValue<string>(),
                Status: obj["status"]?.GetValue<string>() ?? "",
                FieldCount: fieldCount,
                SubmittedByHuman: obj["submitted_by_human"]?.GetValue<bool>() ?? false,
                CreatedAt: obj["created_at"]?.GetValue<string>() ?? ""
            ));
        }
        return list;
    }

    public static ExecuteFillSummary ParseExecuteFillResult(JsonNode? node)
    {
        if (node is not JsonObject obj)
            throw new InvalidOperationException("Invalid execute fill result payload.");
        return new ExecuteFillSummary(
            ApprovalId: obj["approval_id"]?.GetValue<string>() ?? "",
            Status: obj["status"]?.GetValue<string>() ?? "",
            FieldCount: (obj["fields_filled"] as JsonArray)?.Count ?? 0,
            RedactionShieldActive: obj["redaction_shield_active"]?.GetValue<bool>() ?? false,
            PostCardClickFrozen: obj["post_card_click_frozen"]?.GetValue<bool>() ?? false
        );
    }
}
