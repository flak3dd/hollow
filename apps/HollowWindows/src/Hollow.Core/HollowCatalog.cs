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

public sealed record CoherenceGateSummary(
    string Id,
    string Name,
    double Multiplier,
    string Status,
    string Summary,
    string? Remedy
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
    IReadOnlyList<CoherenceGateSummary> Gates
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
            Gates: gates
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
}
