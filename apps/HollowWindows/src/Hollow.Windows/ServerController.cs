using System.Diagnostics;
using System.IO;
using System.Text;
using Hollow.Core;

namespace Hollow.Windows;

/// <summary>
/// Discovers and optionally manages an embedded local <c>hollow-api.exe</c>
/// process beside the Windows client. Falls back cleanly to manual connection
/// when no Windows backend binary is bundled yet.
/// </summary>
public sealed class ServerController : IDisposable
{
    private Process? _process;

    public bool IsRunning => _process is { HasExited: false };

    public static string? ResolveApiBinary()
    {
        var env = Environment.GetEnvironmentVariable("HOLLOW_API_BIN");
        if (!string.IsNullOrWhiteSpace(env) && File.Exists(env)) return env;

        var baseDir = AppContext.BaseDirectory;
        var candidates = new[]
        {
            Path.Combine(baseDir, "hollow-api.exe"),
            Path.Combine(baseDir, "..", "hollow-api.exe"),
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Hollow", "bin", "hollow-api.exe"),
        };
        foreach (var path in candidates)
        {
            var full = Path.GetFullPath(path);
            if (File.Exists(full)) return full;
        }
        return null;
    }

    public async Task<HollowApiClient> StartAndConnectAsync(string dataRoot, int port, CancellationToken cancellationToken)
    {
        var binary = ResolveApiBinary()
            ?? throw new FileNotFoundException("No local hollow-api.exe binary was found beside Hollow.Windows.exe or in %LOCALAPPDATA%\\Hollow\\bin.");

        Directory.CreateDirectory(dataRoot);
        Stop();

        var psi = new ProcessStartInfo
        {
            FileName = binary,
            WorkingDirectory = dataRoot,
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
        };
        psi.Environment["HOLLOW_DATA_DIR"] = dataRoot;
        psi.Environment["HOLLOW_API_PORT"] = port.ToString();
        psi.Environment["RUST_LOG"] = "info";

        var proc = Process.Start(psi)
            ?? throw new InvalidOperationException("Could not start hollow-api.exe.");
        proc.BeginOutputReadLine();
        proc.BeginErrorReadLine();
        _process = proc;

        var tokenPath = Path.Combine(dataRoot, "api.token");
        var deadline = DateTime.UtcNow.AddSeconds(15);
        Exception? lastError = null;
        while (DateTime.UtcNow < deadline)
        {
            cancellationToken.ThrowIfCancellationRequested();
            if (proc.HasExited)
            {
                throw new InvalidOperationException($"hollow-api.exe exited early with code {proc.ExitCode}.");
            }
            if (File.Exists(tokenPath))
            {
                try
                {
                    var token = (await File.ReadAllTextAsync(tokenPath, Encoding.UTF8, cancellationToken)).Trim();
                    if (HollowApiClient.IsValidToken(token))
                    {
                        var client = new HollowApiClient(port, token);
                        try
                        {
                            await client.VerifyHealthAsync(cancellationToken);
                            return client;
                        }
                        catch (Exception ex)
                        {
                            client.Dispose();
                            lastError = ex;
                        }
                    }
                }
                catch (Exception ex)
                {
                    lastError = ex;
                }
            }
            await Task.Delay(250, cancellationToken);
        }

        Stop();
        throw new TimeoutException("Timed out waiting for local hollow-api.exe to pass /healthz." + (lastError is null ? "" : " " + lastError.Message));
    }

    public void Stop()
    {
        if (_process is null) return;
        try
        {
            if (!_process.HasExited)
            {
                _process.Kill(entireProcessTree: true);
                _process.WaitForExit(3000);
            }
        }
        catch { }
        finally
        {
            _process.Dispose();
            _process = null;
        }
    }

    public void Dispose() => Stop();
}
