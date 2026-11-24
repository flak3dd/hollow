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

