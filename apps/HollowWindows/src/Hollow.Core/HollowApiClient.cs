using System.Net;
using System.Net.Http.Headers;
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
