using System.Net;
using System.Net.Http.Headers;
using System.Net.Sockets;
using System.Text;
using System.Text.Json.Nodes;
using Hollow.Core;

var tests = new (string Name, Func<Task> Run)[]
{
    ("uses loopback and bearer authentication", TestAuthentication),
    ("rejects non-local destinations", TestPathRestrictions),
    ("does not follow HTTP redirects", TestRedirect),
    ("sends JSON and decodes the response", TestJson),
    ("preserves empty and raw responses", TestRaw),
    ("reports service errors without success", TestError),
    ("rejects malformed JSON", TestMalformedJson),
    ("rejects oversized response headers", TestOversizedResponse),
    ("validates the exact health contract", TestHealth),
    ("times out stalled response bodies", TestBodyTimeout),
    ("rejects invalid configuration", TestInvalidConfiguration),
    ("decodes 10-gate coherence audit and 1-click auto-fix", TestCoherenceAndAutoFix),
    ("sends live steer nudge, yield, and human_gate resume notes", TestLiveSteerAndHumanGate),
    ("mints iOS companion pairing QR URI", TestCompanionPairing),
    ("starts, inspects, and stops the HTTPS tunnel", TestHttpsTunnelLifecycle),
    ("creates encrypted autofill presets and approves fills without leaking PAN", TestAutofillVaultAndApprovalFlow),
    ("streams multi-event SSE agent payloads cleanly", TestSseStreaming),
    ("provides curated recipes and Chrome 146 Windows blueprints", TestCatalogIntegrity),
    ("shows the default accent as Hollow blue with the shared colour", TestSkinAccents),
};
var failed = 0;
foreach (var test in tests)
{
    try { await test.Run(); Console.WriteLine($"PASS {test.Name}"); }
    catch (Exception ex) { failed++; Console.Error.WriteLine($"FAIL {test.Name}: {ex.Message}"); }
}
Console.WriteLine($"{tests.Length - failed} passed, {failed} failed");
return failed == 0 ? 0 : 1;

static async Task TestAuthentication()
{
    var handler = new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.OK) { Content = new StringContent("ok") });
    using var client = new HollowApiClient(8787, new string('a', 64), handler);
    var data = await client.SendRawAsync("GET", "/healthz");
    Check(Encoding.UTF8.GetString(data) == "ok", "health body");
    Check(handler.Uri?.ToString() == "http://127.0.0.1:8787/healthz", "loopback URI");
    Check(handler.Authorization?.Scheme == "Bearer" && handler.Authorization.Parameter == new string('a', 64), "bearer header");

    var scoped = "hlw_tok_" + new string('b', 64);
    using var scopedClient = new HollowApiClient(8787, scoped, handler);
    var scopedData = await scopedClient.SendRawAsync("GET", "/healthz");
    Check(Encoding.UTF8.GetString(scopedData) == "ok", "scoped token health body");
    Check(handler.Authorization?.Parameter == scoped, "scoped bearer header");
}

static async Task TestPathRestrictions()
{
    var handler = new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.OK));
    using var client = new HollowApiClient(8787, new string('b', 64), handler);
    foreach (var path in new[] { "https://example.com/", "//example.com/", "/\\example.com/", "/bad\r\nheader" })
        await Throws<ArgumentException>(() => client.SendRawAsync("GET", path));
    Check(handler.Count == 0, "rejected paths must not be sent");
}

static async Task TestRedirect()
{
    using var first = new TcpListener(IPAddress.Loopback, 0);
    using var second = new TcpListener(IPAddress.Loopback, 0);
    first.Start(); second.Start();
    var firstPort = ((IPEndPoint)first.LocalEndpoint).Port;
    var secondPort = ((IPEndPoint)second.LocalEndpoint).Port;
    using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
    var server = Task.Run(async () =>
    {
        using var socket = await first.AcceptTcpClientAsync(timeout.Token);
        await using var stream = socket.GetStream();
        using var reader = new StreamReader(stream, Encoding.ASCII, leaveOpen: true);
        while (!string.IsNullOrEmpty(await reader.ReadLineAsync(timeout.Token))) { }
        var response = Encoding.ASCII.GetBytes($"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{secondPort}/capture\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        await stream.WriteAsync(response, timeout.Token);
    });
    using var client = new HollowApiClient(firstPort, new string('f', 64));
    try { await client.SendRawAsync("GET", "/healthz", cancellationToken: timeout.Token); throw new Exception("redirect was accepted"); }
    catch (HollowApiException ex) { Check(ex.StatusCode == 302, "redirect status"); }
    await server;
    Check(!second.Pending(), "redirect target must not receive a request");
}

static async Task TestJson()
{
    var handler = new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.Created) { Content = new StringContent("{\"id\":\"123\"}") });
    using var client = new HollowApiClient(4123, new string('c', 64), handler);
    var reply = await client.SendAsync("POST", "/profiles", new JsonObject { ["name"] = "Example" });
    Check(handler.Method == "POST" && handler.Body == "{\"name\":\"Example\"}", "request payload");
    Check(handler.ContentType == "application/json" && reply?["id"]?.GetValue<string>() == "123", "JSON handling");
}

static async Task TestRaw()
{
    var handler = new StubHandler(request => request.Method == HttpMethod.Delete
        ? new HttpResponseMessage(HttpStatusCode.NoContent)
        : new HttpResponseMessage(HttpStatusCode.OK) { Content = new ByteArrayContent(new byte[] { 0, 1, 255 }) });
    using var client = new HollowApiClient(8787, new string('d', 64), handler);
    Check(await client.SendAsync("DELETE", "/profiles/123") is null, "empty 204");
    var bytes = await client.SendRawAsync("GET", "/profiles/123/cookies/export?format=netscape");
    Check(bytes.SequenceEqual(new byte[] { 0, 1, 255 }), "raw bytes");
    Check(handler.Uri?.Query == "?format=netscape", "query string");
}

static async Task TestError()
{
    var handler = new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.Conflict) { Content = new StringContent("{\"error\":\"Profile is stopped\"}") });
    using var client = new HollowApiClient(8787, new string('e', 64), handler);
    try { await client.SendAsync("POST", "/profiles/123/fingerprint"); throw new Exception("error was not raised"); }
    catch (HollowApiException ex) { Check(ex.StatusCode == 409 && ex.Message == "Profile is stopped", "error body and status"); }
}

static async Task TestMalformedJson()
{
    var handler = new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.OK) { Content = new StringContent("not-json") });
    using var client = new HollowApiClient(8787, new string('a', 64), handler);
    try { await client.SendAsync("GET", "/profiles"); throw new Exception("malformed JSON was accepted"); }
    catch (HollowApiException ex) { Check(ex.Message.Contains("invalid JSON"), "invalid JSON error"); }
}

static async Task TestOversizedResponse()
{
    var handler = new StubHandler(_ =>
    {
        var content = new ByteArrayContent(Array.Empty<byte>());
        content.Headers.ContentLength = 64L * 1024 * 1024 + 1;
        return new HttpResponseMessage(HttpStatusCode.OK) { Content = content };
    });
    using var client = new HollowApiClient(8787, new string('a', 64), handler);
    try { await client.SendRawAsync("GET", "/profiles"); throw new Exception("oversized response was accepted"); }
    catch (HollowApiException ex) { Check(ex.Message.Contains("too large"), "response size error"); }
}

static async Task TestHealth()
{
    using var valid = new HollowApiClient(8787, new string('a', 64), new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.OK) { Content = new StringContent("ok") }));
    await valid.VerifyHealthAsync();
    using var wrongBody = new HollowApiClient(8787, new string('a', 64), new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.OK) { Content = new StringContent("not healthy") }));
    await Throws<HollowApiException>(() => wrongBody.VerifyHealthAsync());
    using var paddedBody = new HollowApiClient(8787, new string('a', 64), new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.OK) { Content = new StringContent(" ok ") }));
    await Throws<HollowApiException>(() => paddedBody.VerifyHealthAsync());
    using var wrongStatus = new HollowApiClient(8787, new string('a', 64), new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.Created) { Content = new StringContent("ok") }));
    await Throws<HollowApiException>(() => wrongStatus.VerifyHealthAsync());
}

static async Task TestBodyTimeout()
{
    var handler = new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.OK) { Content = new StreamContent(new StallingReadStream()) });
    using var client = new HollowApiClient(8787, new string('a', 64), handler, TimeSpan.FromMilliseconds(100));
    await Throws<OperationCanceledException>(() => client.SendRawAsync("GET", "/profiles"));
}

static Task TestInvalidConfiguration()
{
    try { using var ignored = new HollowApiClient(0, new string('a', 64)); throw new Exception("invalid port accepted"); } catch (ArgumentOutOfRangeException) { }
    try { using var ignored = new HollowApiClient(8787, "bad-token"); throw new Exception("invalid token accepted"); } catch (ArgumentException) { }
    return Task.CompletedTask;
}

static async Task TestCoherenceAndAutoFix()
{
    var handler = new StubHandler(req =>
    {
        if (req.RequestUri!.AbsolutePath.EndsWith("/coherence/fix", StringComparison.Ordinal))
        {
            return new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent("""
                {
                  "before_score": 14,
                  "after_score": 89,
                  "purged_waf_tokens": 2,
                  "applied_fixes": ["Synced timezone to Europe/Berlin", "Purged 2 stale cf_clearance cookies"],
                  "report": {
                    "score": 89,
                    "band": "ready",
                    "pillars": { "ip_network": 90, "transport_wire": 88, "browser_hardware": 89, "storage_maturity": 89 },
                    "crowd_similarity_pct": 91.8,
                    "auto_fixable_count": 0,
                    "short_report": "All 10 coherence gates passing.",
                    "gates": [{ "id": "g_tz", "name": "Timezone Parity", "multiplier": 1.0, "status": "pass", "summary": "Aligned to Europe/Berlin" }]
                  }
                }
                """)
            };
        }
        return new HttpResponseMessage(HttpStatusCode.OK)
        {
            Content = new StringContent("""
            {
              "score": 14,
              "band": "veto",
              "pillars": { "ip_network": 78, "transport_wire": 82, "browser_hardware": 64, "storage_maturity": 40 },
              "crowd_similarity_pct": 38.5,
              "auto_fixable_count": 2,
              "short_report": "Vetoed (14/100)",
              "gates": [{ "id": "g_tz", "name": "Timezone Parity", "multiplier": 0.35, "status": "veto", "summary": "Mismatch", "remedy": "Auto-sync timezone" }]
            }
            """)
        };
    });
    using var client = new HollowApiClient(8787, new string('a', 64), handler);
    var audit = await client.GetCoherenceAsync("prof-1");
    Check(audit.Band == "veto" && audit.AutoFixableCount == 2 && audit.Gates.Count == 1, "coherence audit decode");

    var fix = await client.AutoFixCoherenceAsync("prof-1");
    Check(fix.BeforeScore == 14 && fix.AfterScore == 89 && fix.PurgedWafTokens == 2 && fix.AppliedFixes.Count == 2 && fix.Report.Band == "ready", "coherence auto-fix decode");
}

static async Task TestLiveSteerAndHumanGate()
{
    var paths = new List<string>();
    var bodies = new List<string?>();
    var handler = new StubHandler(req =>
    {
        paths.Add(req.RequestUri!.AbsolutePath);
        bodies.Add(req.Content?.ReadAsStringAsync().GetAwaiter().GetResult());
        return new HttpResponseMessage(HttpStatusCode.OK) { Content = new StringContent("{\"id\":\"t-1\",\"state\":\"running\"}") };
    });
    using var client = new HollowApiClient(8787, new string('b', 64), handler);
    await client.NudgeTaskAsync("t-1", "Capture tax_id before finishing");
    await client.YieldTaskAsync("t-1", "Manual 2FA review");
    await client.ResumeTaskAsync("t-1", "OTP 482910 verified");

    Check(paths.SequenceEqual(["/tasks/t-1/nudge", "/tasks/t-1/yield", "/tasks/t-1/resume"]), "live steer/yield/resume paths");
    Check(bodies[0]?.Contains("tax_id") == true && bodies[2]?.Contains("482910") == true, "live steer/resume bodies");
}

static async Task TestCompanionPairing()
{
    var handler = new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.Created)
    {
        Content = new StringContent("""
        {
          "v": 1,
          "token_id": "tok-win-1",
          "token": "hlw_tok_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
          "device_name": "Hayden iPhone",
          "base_url": "https://win-workstation.tailnet.ts.net:8787",
          "host_name": "Windows Workstation",
          "pairing_uri": "hollow://pair?v=1&url=https%3A%2F%2Fwin-workstation.tailnet.ts.net%3A8787&token=hlw_tok_123&host=Windows%20Workstation",
          "expires_at": "2027-01-01T00:00:00Z"
        }
        """)
    });
    using var client = new HollowApiClient(8787, new string('c', 64), handler);
    var res = await client.PairCompanionDeviceAsync("Hayden iPhone", "https://win-workstation.tailnet.ts.net:8787", "Windows Workstation");
    Check(res.TokenId == "tok-win-1" && res.PairingUri.StartsWith("hollow://pair?", StringComparison.Ordinal), "companion pairing decode");
    Check(HollowApiClient.IsValidToken(res.Token), "paired hlw_tok_ token passes validation");
}

static async Task TestHttpsTunnelLifecycle()
{
    var active = false;
    var handler = new StubHandler(req =>
    {
        var path = req.RequestUri!.AbsolutePath;
        if (path == "/tunnel/start") active = true;
        else if (path == "/tunnel/stop") active = false;
        var json = active
            ? """
              {
                "active": true,
                "provider": "cloudflared_quick",
                "public_url": "https://hollow-win-42.trycloudflare.com",
                "host": "hollow-win-42.trycloudflare.com",
                "local_port": 8787,
                "started_at": "2026-12-02T10:00:00Z",
                "pid": 4242,
                "available_providers": [
                  { "id": "cloudflared_quick", "label": "Cloudflare Quick HTTPS Tunnel", "available": true, "requires_url": false, "requires_token": false, "detail": "Zero-account HTTPS" }
                ]
              }
              """
            : """
              {
                "active": false,
                "local_port": 8787,
                "available_providers": [
                  { "id": "cloudflared_quick", "label": "Cloudflare Quick HTTPS Tunnel", "available": true, "requires_url": false, "requires_token": false, "detail": "Zero-account HTTPS" }
                ]
              }
              """;
        return new HttpResponseMessage(HttpStatusCode.OK) { Content = new StringContent(json) };
    });
    using var client = new HollowApiClient(8787, new string('c', 64), handler);

    var initial = await client.GetTunnelStatusAsync();
    Check(!initial.Active && initial.AvailableProviders.Count == 1, "initial tunnel status");

    var started = await client.StartTunnelAsync("cloudflared_quick");
    Check(started.Active && started.PublicUrl == "https://hollow-win-42.trycloudflare.com" && started.Host == "hollow-win-42.trycloudflare.com", "started tunnel status");

    var stopped = await client.StopTunnelAsync();
    Check(!stopped.Active && stopped.PublicUrl is null, "stopped tunnel status");
}

static async Task TestSseStreaming()
{
    const string sseBody =
        ": keep-alive\n\n" +
        "event: step_started\n" +
        "data: {\"seq\":1,\"task_id\":\"t-9\",\"kind\":\"step_started\",\"state\":\"running\",\"step_index\":1,\"detail\":\"Navigate to checkout\",\"timestamp\":\"2026-12-02T09:00:00Z\"}\n\n" +
        "event: human_gate\n" +
        "data: {\"seq\":2,\"task_id\":\"t-9\",\"kind\":\"human_gate\",\"state\":\"awaiting_human\",\"step_index\":2,\"detail\":\"Approve payment\",\"timestamp\":\"2026-12-02T09:00:03Z\"}\n\n";

    var handler = new StubHandler(_ => new HttpResponseMessage(HttpStatusCode.OK)
    {
        Content = new StringContent(sseBody, Encoding.UTF8, "text/event-stream")
    });
    using var client = new HollowApiClient(8787, new string('d', 64), handler);
    var received = new List<HollowSseEvent>();
    await foreach (var evt in client.StreamEventsAsync("/agent/events"))
        received.Add(evt);

    Check(received.Count == 2, $"expected 2 SSE events, got {received.Count}");
    Check(received[0].Kind == "step_started" && received[0].StepIndex == 1, "first SSE event");
    Check(received[1].Kind == "human_gate" && received[1].State == "awaiting_human", "second SSE event");
}

static Task TestCatalogIntegrity()
{
    Check(HollowCatalog.CuratedRecipes.Count >= 4, "curated recipes count");
    Check(HollowCatalog.WindowsBlueprints.Count >= 4, "Windows hardware blueprints count");
    Check(HollowCatalog.WindowsBlueprints.All(b => b.UserAgent.Contains("Chrome/146")), "Chrome 146 UA parity");
    return Task.CompletedTask;
}

static async Task TestAutofillVaultAndApprovalFlow()
{
    var handler = new StubHandler(req =>
    {
        var path = req.RequestUri!.AbsolutePath;
        if (path == "/autofill/presets" && req.Method == HttpMethod.Post)
        {
            return new HttpResponseMessage(HttpStatusCode.Created)
            {
                Content = new StringContent("""
                {
                  "id": "af-1",
                  "kind": "card",
                  "alias": "work_visa",
                  "label": "Work Visa",
                  "handle": "{{card:work_visa}}",
                  "tier": 2,
                  "country_code": "US",
                  "metadata": {
                    "card_brand": "Visa",
                    "card_last4": "4242",
                    "max_amount_cents": 15000,
                    "masked_summary": "Visa •••• 4242 (12/30)"
                  }
                }
                """)
            };
        }
        if (path == "/autofill/approvals")
        {
            return new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent("""
                [
                  {
                    "id": "app-win-1",
                    "nonce": "deadbeef1234",
                    "preset_kind": "card",
                    "preset_label": "Work Visa",
                    "preset_summary": "Visa •••• 4242 (12/30)",
                    "origin": "http://127.0.0.1:8787",
                    "visible_total": "$49.00",
                    "dom_form_hash": "hash123",
                    "hard_blocked": false,
                    "non_submit_enforced": true,
                    "fields": [
                      { "field_key": "card_number", "selected_by_default": true },
                      { "field_key": "card_cvv", "selected_by_default": true }
                    ],
                    "guardrails": [
                      { "severity": "ok", "message": "Within spend cap" }
                    ]
                  }
                ]
                """)
            };
        }
        if (path == "/autofill/approvals/app-win-1/approve")
        {
            return new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent("""
                {
                  "approval_id": "app-win-1",
                  "status": "filled",
                  "fields_filled": ["card_number", "card_cvv"],
                  "cdp_injected_count": 2,
                  "redaction_shield_active": true,
                  "post_card_click_frozen": true
                }
                """)
            };
        }
        return new HttpResponseMessage(HttpStatusCode.OK) { Content = new StringContent("[]") };
    });

    using var client = new HollowApiClient(8787, new string('e', 64), handler);
    var created = await client.CreateAutofillPresetAsync(new JsonObject
    {
        ["kind"] = "card",
        ["alias"] = "work_visa",
        ["label"] = "Work Visa",
        ["card_number"] = "4242424242424242"
    });
    Check(created.Handle == "{{card:work_visa}}" && created.MaxAmountCents == 15000, "created blind card summary");

    var pending = await client.ListPendingFillApprovalsAsync();
    Check(pending.Count == 1 && pending[0].NonSubmitEnforced && pending[0].DefaultFieldKeys.Count == 2, "pending approval decode");

    var res = await client.ApproveFillAsync(
        pending[0].Id,
        pending[0].Nonce,
        pending[0].DefaultFieldKeys,
        pending[0].Origin,
        pending[0].VisibleTotal,
        pending[0].DomFormHash);
    Check(res.Status == "filled" && res.PostCardClickFrozen && res.RedactionShieldActive && res.FieldCount == 2, "approved fill result");
}

static async Task Throws<T>(Func<Task> action) where T : Exception
{
    try { await action(); } catch (T) { return; }
    throw new Exception($"Expected {typeof(T).Name}");
}
static Task TestSkinAccents()
{
    // The wire value stays "indigo" so saved skins and other clients keep working.
    Check(SkinAccents.Default == "indigo", "default wire value");
    Check(SkinAccents.Values.SequenceEqual(new[] { "indigo", "teal", "amber", "rose", "moss", "slate" }), "accent values");
    Check(SkinAccents.Label("indigo") == "Hollow blue", "default label");
    Check(SkinAccents.Label("teal") == "Teal", "other labels");
    Check(SkinAccents.DefaultHex == DesignTokens.Dark.Accent, "default colour is the token accent");

    // DesignTokens.cs is generated; make sure it matches design/tokens.json.
    var json = JsonNode.Parse(File.ReadAllText(TokensPath()))!;
    Check(string.Equals((string?)json["color"]?["accent"]?["dark"], DesignTokens.Dark.Accent, StringComparison.OrdinalIgnoreCase), "accent matches tokens.json");
    Check(string.Equals((string?)json["color"]?["bg.deep"]?["dark"], DesignTokens.Dark.BgDeep, StringComparison.OrdinalIgnoreCase), "page colour matches tokens.json");
    return Task.CompletedTask;
}

static string TokensPath([System.Runtime.CompilerServices.CallerFilePath] string source = "") =>
    Path.GetFullPath(Path.Combine(Path.GetDirectoryName(source)!, "../../../../design/tokens.json"));

static void Check(bool condition, string message) { if (!condition) throw new Exception(message); }

sealed class StubHandler(Func<HttpRequestMessage, HttpResponseMessage> responder) : HttpMessageHandler
{
    public Uri? Uri { get; private set; }
    public AuthenticationHeaderValue? Authorization { get; private set; }
    public string? Method { get; private set; }
    public string? Body { get; private set; }
    public string? ContentType { get; private set; }
    public int Count { get; private set; }
    protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
    {
        Count++; Uri = request.RequestUri; Authorization = request.Headers.Authorization; Method = request.Method.Method;
        Body = request.Content is null ? null : await request.Content.ReadAsStringAsync(cancellationToken);
        ContentType = request.Content?.Headers.ContentType?.MediaType;
        return responder(request);
    }
}

sealed class StallingReadStream : Stream
{
    public override bool CanRead => true;
    public override bool CanSeek => false;
    public override bool CanWrite => false;
    public override long Length => throw new NotSupportedException();
    public override long Position { get => throw new NotSupportedException(); set => throw new NotSupportedException(); }
    public override void Flush() { }
    public override int Read(byte[] buffer, int offset, int count) => throw new NotSupportedException();
    public override long Seek(long offset, SeekOrigin origin) => throw new NotSupportedException();
    public override void SetLength(long value) => throw new NotSupportedException();
    public override void Write(byte[] buffer, int offset, int count) => throw new NotSupportedException();
    public override ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken cancellationToken = default) => new(Stall(cancellationToken));
    private static async Task<int> Stall(CancellationToken token) { await Task.Delay(Timeout.InfiniteTimeSpan, token); return 0; }
}

