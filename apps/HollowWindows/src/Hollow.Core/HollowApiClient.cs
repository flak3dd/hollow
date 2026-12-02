using System.Net;
using System.Net.Http.Headers;
using System.Runtime.CompilerServices;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Hollow.Core;

/// <summary>Authenticated local API transport. Tokens are never placed in URLs.</summary>
public sealed class HollowApiClient : IDisposable
{
    private const int MaxResponseBytes = 64 * 1024 * 1024;
    private readonly HttpClient _http;
    private readonly Uri _baseUri;
    private readonly string _token;
    private readonly TimeSpan _requestTimeout;

    public HollowApiClient(int port, string token, HttpMessageHandler? handler = null, TimeSpan? requestTimeout = null)
    {
        if (port is < 1 or > 65535) throw new ArgumentOutOfRangeException(nameof(port));
        if (!IsValidToken(token))
            throw new ArgumentException("The local API token must be 64 hexadecimal characters or a scoped hlw_tok_<64 hex> token.", nameof(token));
        _requestTimeout = requestTimeout ?? TimeSpan.FromSeconds(180);
        if (_requestTimeout <= TimeSpan.Zero || _requestTimeout > TimeSpan.FromSeconds(180))
            throw new ArgumentOutOfRangeException(nameof(requestTimeout));

        _baseUri = new Uri($"http://127.0.0.1:{port}/");
        _token = token;
        // Never forward a bearer token via a redirect or configured system proxy.
        _http = new HttpClient(handler ?? new HttpClientHandler { AllowAutoRedirect = false, UseProxy = false });
        _http.Timeout = Timeout.InfiniteTimeSpan;
    }

    public static bool IsValidToken(string? token)
    {
        if (string.IsNullOrEmpty(token)) return false;
        if (token.Length == 64 && token.All(Uri.IsHexDigit)) return true;
        if (token.StartsWith("hlw_tok_", StringComparison.Ordinal) && token.Length == 72)
            return token.AsSpan(8).ToArray().All(Uri.IsHexDigit);
        return false;
    }

    public async Task<JsonNode?> SendAsync(string method, string path, JsonNode? body = null, CancellationToken cancellationToken = default)
    {
        var bytes = body is null ? null : Encoding.UTF8.GetBytes(body.ToJsonString());
        var response = await SendRawAsync(method, path, bytes, "application/json", cancellationToken).ConfigureAwait(false);
        if (response.Length == 0) return null;
        try { return JsonNode.Parse(response); }
        catch (JsonException ex) { throw new HollowApiException(null, "The local service returned invalid JSON.", ex); }
    }

    public async Task VerifyHealthAsync(CancellationToken cancellationToken = default)
    {
        var reply = await SendRawAsync("GET", "/healthz", cancellationToken: cancellationToken, expectedStatusCode: HttpStatusCode.OK).ConfigureAwait(false);
        if (!reply.AsSpan().SequenceEqual("ok"u8)) throw new HollowApiException(200, "The local service did not return the expected health response.");
    }

    // ---- Modern Hollow Calm API helpers (10-gate Coherence, Live Steer, Companion Pairing, Cloud Vault, SSE) ----

    public async Task<CoherenceAuditSummary> GetCoherenceAsync(string profileId, CancellationToken ct = default)
    {
        var node = await SendAsync("GET", $"/profiles/{Uri.EscapeDataString(profileId)}/coherence", cancellationToken: ct).ConfigureAwait(false);
        return HollowCatalog.ParseCoherence(node);
    }

    public async Task<CoherenceFixSummary> AutoFixCoherenceAsync(string profileId, CancellationToken ct = default)
    {
        var node = await SendAsync("POST", $"/profiles/{Uri.EscapeDataString(profileId)}/coherence/fix", new JsonObject(), ct).ConfigureAwait(false);
        return HollowCatalog.ParseCoherenceFix(node);
    }

    public async Task<JsonNode?> PurgeWafCookiesAsync(string profileId, CancellationToken ct = default) =>
        await SendAsync("POST", $"/profiles/{Uri.EscapeDataString(profileId)}/cookies/purge-waf", new JsonObject(), ct).ConfigureAwait(false);

    public async Task<JsonNode?> NudgeTaskAsync(string taskId, string message, CancellationToken ct = default) =>
        await SendAsync("POST", $"/tasks/{Uri.EscapeDataString(taskId)}/nudge", new JsonObject { ["message"] = message }, ct).ConfigureAwait(false);

    public async Task<JsonNode?> YieldTaskAsync(string taskId, string? reason = null, CancellationToken ct = default)
    {
        var body = new JsonObject();
        if (!string.IsNullOrWhiteSpace(reason)) body["reason"] = reason;
        return await SendAsync("POST", $"/tasks/{Uri.EscapeDataString(taskId)}/yield", body, ct).ConfigureAwait(false);
    }

    public async Task<JsonNode?> ResumeTaskAsync(string taskId, string? operatorNote = null, CancellationToken ct = default)
    {
        var body = new JsonObject();
        if (!string.IsNullOrWhiteSpace(operatorNote)) body["operator_note"] = operatorNote;
        return await SendAsync("POST", $"/tasks/{Uri.EscapeDataString(taskId)}/resume", body, ct).ConfigureAwait(false);
    }

    public async Task<JsonNode?> ListBatchesAsync(CancellationToken ct = default) =>
        await SendAsync("GET", "/batches", cancellationToken: ct).ConfigureAwait(false);

    public async Task<CompanionPairResult> PairCompanionDeviceAsync(
        string deviceName,
        string? baseUrl = null,
        string? hostName = null,
        CancellationToken ct = default)
    {
        var body = new JsonObject { ["device_name"] = deviceName };
        if (!string.IsNullOrWhiteSpace(baseUrl)) body["base_url"] = baseUrl.Trim();
        if (!string.IsNullOrWhiteSpace(hostName)) body["host_name"] = hostName.Trim();
        var node = await SendAsync("POST", "/companion/pair", body, ct).ConfigureAwait(false);
        return HollowCatalog.ParseCompanionPair(node);
    }

    public async Task<TunnelStatusSummary> GetTunnelStatusAsync(CancellationToken ct = default)
    {
        var node = await SendAsync("GET", "/tunnel/status", cancellationToken: ct).ConfigureAwait(false);
        return HollowCatalog.ParseTunnelStatus(node);
    }

    public async Task<TunnelStatusSummary> StartTunnelAsync(
        string provider = "cloudflared_quick",
        string? publicUrl = null,
        string? tunnelToken = null,
        CancellationToken ct = default)
    {
        var body = new JsonObject { ["provider"] = provider };
        if (!string.IsNullOrWhiteSpace(publicUrl)) body["public_url"] = publicUrl.Trim();
        if (!string.IsNullOrWhiteSpace(tunnelToken)) body["tunnel_token"] = tunnelToken.Trim();
        var node = await SendAsync("POST", "/tunnel/start", body, ct).ConfigureAwait(false);
        return HollowCatalog.ParseTunnelStatus(node);
    }

    public async Task<TunnelStatusSummary> StopTunnelAsync(CancellationToken ct = default)
    {
        var node = await SendAsync("POST", "/tunnel/stop", new JsonObject(), ct).ConfigureAwait(false);
        return HollowCatalog.ParseTunnelStatus(node);
    }

    public async Task<JsonNode?> ListScopedTokensAsync(CancellationToken ct = default) =>
        await SendAsync("GET", "/auth/tokens", cancellationToken: ct).ConfigureAwait(false);

    public async Task RevokeScopedTokenAsync(string tokenId, CancellationToken ct = default) =>
        await SendRawAsync("DELETE", $"/auth/tokens/{Uri.EscapeDataString(tokenId)}", cancellationToken: ct).ConfigureAwait(false);

    public async Task<JsonNode?> GetCloudSyncStatusAsync(CancellationToken ct = default) =>
        await SendAsync("GET", "/cloud-sync/status", cancellationToken: ct).ConfigureAwait(false);

    public async Task<JsonNode?> PushCloudSyncAsync(CancellationToken ct = default) =>
        await SendAsync("POST", "/cloud-sync/push", new JsonObject(), ct).ConfigureAwait(false);

    public async Task<JsonNode?> PullCloudSyncAsync(CancellationToken ct = default) =>
        await SendAsync("POST", "/cloud-sync/pull", new JsonObject(), ct).ConfigureAwait(false);

    public Uri BaseUri => _baseUri;

    public async Task<IReadOnlyList<AutofillPresetSummary>> ListAutofillPresetsAsync(CancellationToken ct = default)
    {
        var node = await SendAsync("GET", "/autofill/presets", cancellationToken: ct).ConfigureAwait(false);
        return HollowCatalog.ParseAutofillPresets(node);
    }

    public async Task<AutofillPresetSummary> CreateAutofillPresetAsync(JsonObject body, CancellationToken ct = default)
    {
        var node = await SendAsync("POST", "/autofill/presets", body, ct).ConfigureAwait(false);
        var wrapped = new JsonArray { node?.DeepClone() };
        return HollowCatalog.ParseAutofillPresets(wrapped).First();
    }

    public async Task DeleteAutofillPresetAsync(string presetId, CancellationToken ct = default) =>
        await SendRawAsync("DELETE", $"/autofill/presets/{Uri.EscapeDataString(presetId)}", cancellationToken: ct).ConfigureAwait(false);

    public async Task<IReadOnlyList<PendingFillApprovalSummary>> ListPendingFillApprovalsAsync(CancellationToken ct = default)
    {
        var node = await SendAsync("GET", "/autofill/approvals", cancellationToken: ct).ConfigureAwait(false);
        return HollowCatalog.ParsePendingFillApprovals(node);
    }

    public async Task<ExecuteFillSummary> ApproveFillAsync(
        string approvalId,
        string nonce,
        IReadOnlyList<string> selectedFields,
        string? currentOrigin = null,
        string? currentVisibleTotal = null,
        string? currentDomFormHash = null,
        CancellationToken ct = default)
    {
        var fieldsArr = new JsonArray();
        foreach (var f in selectedFields) fieldsArr.Add(f);
        var body = new JsonObject
        {
            ["nonce"] = nonce,
            ["selected_fields"] = fieldsArr,
            ["approval_source"] = "windows_desktop"
        };
        if (!string.IsNullOrWhiteSpace(currentOrigin)) body["current_origin"] = currentOrigin;
        if (!string.IsNullOrWhiteSpace(currentVisibleTotal)) body["current_visible_total"] = currentVisibleTotal;
        if (!string.IsNullOrWhiteSpace(currentDomFormHash)) body["current_dom_form_hash"] = currentDomFormHash;
        var node = await SendAsync("POST", $"/autofill/approvals/{Uri.EscapeDataString(approvalId)}/approve", body, ct).ConfigureAwait(false);
        return HollowCatalog.ParseExecuteFillResult(node);
    }

    public async Task RejectFillAsync(string approvalId, string? reason = null, CancellationToken ct = default)
    {
        var body = new JsonObject { ["approval_source"] = "windows_desktop" };
        if (!string.IsNullOrWhiteSpace(reason)) body["reason"] = reason;
        await SendAsync("POST", $"/autofill/approvals/{Uri.EscapeDataString(approvalId)}/reject", body, ct).ConfigureAwait(false);
    }

    public async Task<IReadOnlyList<AutofillReceiptSummary>> ListAutofillReceiptsAsync(int limit = 25, CancellationToken ct = default)
    {
        var node = await SendAsync("GET", $"/autofill/receipts?limit={limit}", cancellationToken: ct).ConfigureAwait(false);
        return HollowCatalog.ParseAutofillReceipts(node);
    }

    /// <summary>Streams Server-Sent Events from <c>/agent/events</c> or <c>/tasks/{id}/events</c>.</summary>
    public async IAsyncEnumerable<HollowSseEvent> StreamEventsAsync(
        string path = "/agent/events",
        [EnumeratorCancellation] CancellationToken cancellationToken = default)
    {
        if (string.IsNullOrEmpty(path) || !path.StartsWith('/') || path.StartsWith("//", StringComparison.Ordinal) ||
            path.Contains('\\') || path.Any(char.IsControl))
            throw new ArgumentException("Only an absolute local API path is permitted.", nameof(path));
        var uri = new Uri(_baseUri, path);
        if (uri.Scheme != Uri.UriSchemeHttp || uri.Host != "127.0.0.1" || uri.Port != _baseUri.Port)
            throw new ArgumentException("The API destination must be the configured loopback service.", nameof(path));

        using var request = new HttpRequestMessage(HttpMethod.Get, uri);
        request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", _token);
        request.Headers.Accept.Add(new MediaTypeWithQualityHeaderValue("text/event-stream"));

        using var response = await _http.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, cancellationToken).ConfigureAwait(false);
        if (!response.IsSuccessStatusCode)
            throw new HollowApiException((int)response.StatusCode, $"SSE stream rejected with HTTP {(int)response.StatusCode}.");

        await using var stream = await response.Content.ReadAsStreamAsync(cancellationToken).ConfigureAwait(false);
        using var reader = new StreamReader(stream, Encoding.UTF8);
        var dataLines = new List<string>();

        while (!cancellationToken.IsCancellationRequested)
        {
            var line = await reader.ReadLineAsync(cancellationToken).ConfigureAwait(false);
            if (line is null) break;
            if (line.StartsWith("data:", StringComparison.Ordinal))
            {
                dataLines.Add(line.AsSpan(5).TrimStart().ToString());
            }
            else if (line.Length == 0 && dataLines.Count > 0)
            {
                var payload = string.Join('\n', dataLines);
                dataLines.Clear();
                var parsed = HollowCatalog.TryParseSseEvent(payload);
                if (parsed is not null) yield return parsed;
            }
        }
        if (dataLines.Count > 0)
        {
            var parsed = HollowCatalog.TryParseSseEvent(string.Join('\n', dataLines));
            if (parsed is not null) yield return parsed;
        }
    }

    public async Task<byte[]> SendRawAsync(string method, string path, byte[]? body = null, string? contentType = null, CancellationToken cancellationToken = default, HttpStatusCode? expectedStatusCode = null)
    {
        if (string.IsNullOrEmpty(path) || !path.StartsWith('/') || path.StartsWith("//", StringComparison.Ordinal) ||
            path.Contains('\\') || path.Any(char.IsControl))
            throw new ArgumentException("Only an absolute local API path is permitted.", nameof(path));
        var uri = new Uri(_baseUri, path);
        if (uri.Scheme != Uri.UriSchemeHttp || uri.Host != "127.0.0.1" || uri.Port != _baseUri.Port)
            throw new ArgumentException("The API destination must be the configured loopback service.", nameof(path));
        var verb = method.ToUpperInvariant();
        if (verb is not ("GET" or "POST" or "PUT" or "PATCH" or "DELETE"))
            throw new ArgumentException("Unsupported API method.", nameof(method));

        using var request = new HttpRequestMessage(new HttpMethod(verb), uri);
        request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", _token);
        if (body is not null)
        {
            request.Content = new ByteArrayContent(body);
            request.Content.Headers.ContentType = new MediaTypeHeaderValue(contentType ?? "application/json");
        }
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeout.CancelAfter(_requestTimeout);
        using var response = await _http.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, timeout.Token).ConfigureAwait(false);
        if (expectedStatusCode is not null && response.StatusCode != expectedStatusCode)
            throw new HollowApiException((int)response.StatusCode, $"The local service returned an unexpected HTTP status: {(int)response.StatusCode}.");
        if (response.Content.Headers.ContentLength > MaxResponseBytes)
            throw new HollowApiException((int)response.StatusCode, "The local service response was too large.");
        var bytes = await ReadLimitedAsync(response.Content, timeout.Token).ConfigureAwait(false);
        if (!response.IsSuccessStatusCode)
        {
            string message = $"Local service returned HTTP {(int)response.StatusCode}.";
            try
            {
                var json = JsonNode.Parse(bytes);
                var detail = json?["message"]?.GetValue<string>() ?? json?["error"]?.GetValue<string>();
                if (!string.IsNullOrWhiteSpace(detail)) message = detail;
            }
            catch (Exception ex) when (ex is JsonException or InvalidOperationException) { }
            throw new HollowApiException((int)response.StatusCode, message);
        }
        return bytes;
    }

    private static async Task<byte[]> ReadLimitedAsync(HttpContent content, CancellationToken cancellationToken)
    {
        await using var stream = await content.ReadAsStreamAsync(cancellationToken).ConfigureAwait(false);
        using var output = new MemoryStream();
        var buffer = new byte[81920];
        int count;
        while ((count = await stream.ReadAsync(buffer, cancellationToken).ConfigureAwait(false)) > 0)
        {
            if (output.Length + count > MaxResponseBytes)
                throw new HollowApiException(null, "The local service response was too large.");
            output.Write(buffer, 0, count);
        }
        return output.ToArray();
    }

    public void Dispose() => _http.Dispose();
}

public sealed class HollowApiException : Exception
{
    public int? StatusCode { get; }
    public HollowApiException(int? statusCode, string message, Exception? inner = null) : base(message, inner)
        => StatusCode = statusCode;
}
