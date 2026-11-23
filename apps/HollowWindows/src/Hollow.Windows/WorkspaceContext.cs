using System.Windows;
using System.Windows.Threading;
using Hollow.Core;

namespace Hollow.Windows;

/// <summary>UI state shared between screens; it never persists the API token.</summary>
public sealed class WorkspaceContext : IDisposable
{
    private readonly Dispatcher? _dispatcher;
    private CancellationTokenSource _sessionCts = new();

    public WorkspaceContext(Dispatcher? dispatcher = null)
    {
        _dispatcher = dispatcher ?? Application.Current?.Dispatcher;
    }

    public HollowApiClient? Api { get; private set; }
    public string? DataRoot { get; private set; }
    public string? SelectedProfileId { get; private set; }
    public string? SelectedProfileName { get; private set; }
    public CancellationToken SessionToken => _sessionCts.Token;

    public event EventHandler? ConnectionChanged;
    public event EventHandler? SelectionChanged;
    public event Action<string, bool>? StatusChanged;

    public HollowApiClient RequireApi() => Api ?? throw new InvalidOperationException("Connect to a local Hollow service first.");

    public void Connect(HollowApiClient api, string dataRoot)
    {
        InvokeOnUi(() =>
        {
            var previousApi = Api;
            ResetSessionToken();
            Api = api;
            DataRoot = dataRoot;
            SelectedProfileId = null;
            SelectedProfileName = null;
            SelectionChanged?.Invoke(this, EventArgs.Empty);
            ConnectionChanged?.Invoke(this, EventArgs.Empty);
            previousApi?.Dispose();
        });
    }

    public void Disconnect()
    {
        InvokeOnUi(() =>
        {
            var previousApi = Api;
            ResetSessionToken();
            Api = null;
            DataRoot = null;
            SelectedProfileId = null;
            SelectedProfileName = null;
            SelectionChanged?.Invoke(this, EventArgs.Empty);
            ConnectionChanged?.Invoke(this, EventArgs.Empty);
            previousApi?.Dispose();
        });
    }

    public void SelectProfile(string? id, string? name)
    {
        InvokeOnUi(() =>
        {
            SelectedProfileId = id;
            SelectedProfileName = name;
            SelectionChanged?.Invoke(this, EventArgs.Empty);
        });
    }

    public void Report(string message, bool error = false)
    {
        InvokeOnUi(() => StatusChanged?.Invoke(message, error));
    }

    public void Dispose()
    {
        try { _sessionCts.Cancel(); } catch (ObjectDisposedException) { }
        _sessionCts.Dispose();
        Api?.Dispose();
        Api = null;
    }

    private void ResetSessionToken()
    {
        var old = _sessionCts;
        _sessionCts = new CancellationTokenSource();
        try { old.Cancel(); } catch (ObjectDisposedException) { }
        old.Dispose();
    }

    private void InvokeOnUi(Action action)
    {
        if (_dispatcher is null || _dispatcher.CheckAccess())
        {
            action();
        }
        else
        {
            _dispatcher.Invoke(action);
        }
    }
}
