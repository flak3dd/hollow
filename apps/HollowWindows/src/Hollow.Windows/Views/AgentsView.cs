using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Threading;
using Hollow.Core;

namespace Hollow.Windows.Views;

/// <summary>Creates and observes API-owned local agent tasks. It never owns their lifetime.</summary>
public sealed class AgentsView : UserControl
{
    private readonly WorkspaceContext _context;
    private readonly DispatcherTimer _timer = new() { Interval = TimeSpan.FromSeconds(5) };
    private readonly TextBlock _connection = Text();
    private readonly TextBlock _profile = Text();
    private readonly TextBlock _provider = Text();
    private readonly TextBlock _providerStatus = Text();
    private readonly TextBlock _taskStatus = Text();
    private readonly TextBlock _taskActionStatus = Text();
    private readonly TextBlock _runAvailability = Text();
    private readonly TextBlock _actionStatus = Text();
    private readonly ComboBox _endpoints = new() { MinWidth = 220, MaxWidth = 520, HorizontalAlignment = HorizontalAlignment.Left };
    private readonly ComboBox _closureTier = new() { MinWidth = 180, MaxWidth = 320, HorizontalAlignment = HorizontalAlignment.Left };
    private readonly Button _selectEndpoint = new() { Content = "Use selected endpoint" };
    private readonly Button _refresh = new() { Content = "Refresh tasks, batches & provider" };
    private readonly Button _run = new() { Content = "Run on selected profile" };
    private readonly TextBox _prompt = new() { AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, MinHeight = 90, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
    private readonly TextBox _url = new();
    private readonly TextBox _maxSteps = new();
    private readonly TextBox _site = new();
    private readonly TextBox _username = new();
    private readonly PasswordBox _password = new();
    private readonly StackPanel _taskList = new();
    private readonly StackPanel _batchList = new();
    private readonly TextBlock _sseStatus = Text();
    private readonly List<TaskView> _tasks = new();
    private readonly HashSet<string> _expanded = new(StringComparer.Ordinal);
    private readonly HashSet<string> _cancelling = new(StringComparer.Ordinal);
    private readonly List<(Button Button, string Id)> _cancelButtons = new();
    private CancellationTokenSource? _sseCts;
    private bool _attached;
    private bool _refreshing;
    private bool _refreshAgain;
    private bool _providerBusy;
    private bool _providerReady;
    private bool _starting;
    private bool _hasSnapshot;
    private bool _fresh;
    private int _generation;
    private int _revision;

    public AgentsView(WorkspaceContext context)
    {
        _context = context ?? throw new ArgumentNullException(nameof(context));
        Content = BuildContent();
        _timer.Tick += (_, _) => { if (_context.Api is not null) _ = RefreshTasksAsync(); };
        AutomationProperties.SetLiveSetting(_actionStatus, AutomationLiveSetting.Polite);
        AutomationProperties.SetLiveSetting(_taskActionStatus, AutomationLiveSetting.Polite);
        AutomationProperties.SetLiveSetting(_providerStatus, AutomationLiveSetting.Polite);
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
        UpdateProfile();
        UpdateControls();
    }

    private UIElement BuildContent()
    {
        var page = new StackPanel { Margin = new Thickness(24), MaxWidth = 1000, HorizontalAlignment = HorizontalAlignment.Stretch };
        page.Children.Add(Heading("Agents and automation", 26));
        page.Children.Add(Paragraph("Configure your OpenAI-compatible model endpoint and run or monitor local profile tasks."));
        page.Children.Add(_connection);

        var provider = Section("Model provider");
        provider.Children.Add(Paragraph("The browser runs through the local service, while the configured model provider receives page observations and returns browser actions."));
        provider.Children.Add(_provider);
        AutomationProperties.SetName(_endpoints, "Saved model endpoints");
        _endpoints.SelectionChanged += (_, _) => UpdateControls();
        provider.Children.Add(Labeled("Saved endpoint", _endpoints));
        _selectEndpoint.Margin = new Thickness(0, 4, 0, 4);
        AutomationProperties.SetHelpText(_selectEndpoint, "Makes the selected saved model endpoint active for local tasks.");
        _selectEndpoint.Click += async (_, _) => await SelectEndpointAsync();
        provider.Children.Add(_selectEndpoint);
        provider.Children.Add(_providerStatus);
        page.Children.Add(Card(provider));

        var compose = Section("Local profile task");
        compose.Children.Add(_profile);
        compose.Children.Add(Paragraph("An agent can navigate, click, fill forms, receive mid-flight Live Steer notes, and pause at human_gate for payment or 2FA approval."));
        compose.Children.Add(Paragraph("Quick-fill curated recipes:"));
        var recipeBar = new WrapPanel { Margin = new Thickness(0, 2, 0, 8) };
        foreach (var recipe in HollowCatalog.CuratedRecipes)
        {
            var btn = new Button { Content = recipe.Title, ToolTip = recipe.Subtitle };
            btn.Click += (_, _) =>
            {
                _prompt.Text = recipe.Prompt;
                _url.Text = recipe.DefaultUrl ?? "";
                foreach (ComboBoxItem item in _closureTier.Items)
                    if ((string?)item.Tag == recipe.ClosureTier) { _closureTier.SelectedItem = item; break; }
            };
            recipeBar.Children.Add(btn);
        }
        compose.Children.Add(recipeBar);
        compose.Children.Add(Labeled("Task description", _prompt));
        compose.Children.Add(Labeled("Start URL (optional)", _url));
        compose.Children.Add(Paragraph("When the URL is blank the service uses the current page, or extracts the first HTTP(S) URL from the task."));
        _closureTier.Items.Add(new ComboBoxItem { Content = "Human Gate (pause before payment / 2FA / irreversible submit)", Tag = "human_gate" });
        _closureTier.Items.Add(new ComboBoxItem { Content = "Autonomous (auto-complete when proof passes)", Tag = "auto" });
        _closureTier.Items.Add(new ComboBoxItem { Content = "Skim (read-only / non-destructive)", Tag = "skim" });
        _closureTier.SelectedIndex = 0;
        compose.Children.Add(Labeled("Closure safety policy", _closureTier));
        compose.Children.Add(Labeled("Maximum steps (optional, 1–64; default 24)", _maxSteps));

        var credentials = new Expander { Header = "Optional site login (redacted from model prompts)", Margin = new Thickness(0, 8, 0, 8) };
        AutomationProperties.SetName(credentials, "Optional site login");
        var login = new StackPanel();
        login.Children.Add(Paragraph("Passwords are redacted from model prompts and matched only against the specified site origin. For long-lived secrets, prefer the Vault API."));
        login.Children.Add(Labeled("Site host or URL", _site));
        login.Children.Add(Labeled("Username", _username));
        login.Children.Add(Labeled("Password", _password));
        credentials.Content = login;
        compose.Children.Add(credentials);
        _run.Margin = new Thickness(0, 6, 0, 6);
        AutomationProperties.SetHelpText(_run, "Starts the entered task on the currently selected profile after confirmation.");
        _run.Click += async (_, _) => await StartTaskAsync();
        compose.Children.Add(_run);
        compose.Children.Add(_runAvailability);
        compose.Children.Add(_actionStatus);
        page.Children.Add(Card(compose));

        var history = Section("Live task activity & Live Steer");
        history.Children.Add(Paragraph("Streams live step_started / human_gate / task_finished SSE events from /agent/events with automatic 5-second fallback polling."));
        history.Children.Add(_sseStatus);
        _refresh.Margin = new Thickness(0, 4, 0, 8);
        _refresh.Click += (_, _) => { _ = RefreshTasksAsync(); _ = RefreshProviderAsync(); _ = RefreshBatchesAsync(); };
        history.Children.Add(_refresh);
        history.Children.Add(_taskStatus);
        history.Children.Add(_taskActionStatus);
        history.Children.Add(_taskList);
        page.Children.Add(Card(history));

        var batchesCard = Section("Fleet Batches");
        batchesCard.Children.Add(Paragraph("Multi-profile concurrent batches running across isolated regional profiles."));
        batchesCard.Children.Add(_batchList);
        page.Children.Add(Card(batchesCard));

        return new ScrollViewer { Content = page, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
    }

    private static TextBlock Text() => new() { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 3, 0, 3) };
    private static TextBlock Paragraph(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 4, 0, 6) };
    private static TextBlock Heading(string text, double size) => new() { Text = text, FontSize = size, FontWeight = FontWeights.SemiBold, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 0, 0, 8) };
    private static StackPanel Section(string title)
    {
        var panel = new StackPanel();
        panel.Children.Add(Heading(title, 18));
        return panel;
    }
    private static Border Card(UIElement child) => new()
    {
        Child = child,
        BorderBrush = SystemColors.ActiveBorderBrush,
        BorderThickness = new Thickness(1),
        CornerRadius = new CornerRadius(5),
        Padding = new Thickness(16),
        Margin = new Thickness(0, 14, 0, 0)
    };
    private static StackPanel Labeled(string text, Control control)
    {
        var panel = new StackPanel { Margin = new Thickness(0, 5, 0, 5) };
        var label = new Label { Content = text, Target = control, Padding = new Thickness(0, 0, 0, 4) };
        AutomationProperties.SetName(control, text);
        panel.Children.Add(label);
        panel.Children.Add(control);
        return panel;
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        if (_attached) return;
        _attached = true;
        _generation++;
        _context.ConnectionChanged += OnConnectionChanged;
        _context.SelectionChanged += OnSelectionChanged;
        _timer.Start();
        ResetConnectionState();
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        if (!_attached) return;
        _attached = false;
        _generation++;
        _timer.Stop();
        StopSse();
        _context.ConnectionChanged -= OnConnectionChanged;
        _context.SelectionChanged -= OnSelectionChanged;
        // In-flight HTTP requests are not task cancellation requests.
    }

    private void OnConnectionChanged(object? sender, EventArgs e) => OnUiThread(() => { if (_attached) ResetConnectionState(); });
    private void OnSelectionChanged(object? sender, EventArgs e) => OnUiThread(() => { if (_attached) { UpdateProfile(); UpdateControls(); } });
    private void OnUiThread(Action action)
    {
        if (Dispatcher.CheckAccess()) action();
        else Dispatcher.BeginInvoke(action);
    }

    private void ResetConnectionState()
    {
        _generation++;
        _revision++;
        _refreshing = _refreshAgain = _providerBusy = _starting = _hasSnapshot = _fresh = false;
        _providerReady = false;
        _cancelling.Clear();
        _tasks.Clear();
        _expanded.Clear();
        _endpoints.Items.Clear();
        _provider.Text = "Model provider not loaded.";
        _providerStatus.Text = "";
        _actionStatus.Text = "";
        _taskActionStatus.Text = "";
        UpdateProfile();
        RenderTasks();
        UpdateControls();
        if (_context.Api is null)
        {
            StopSse();
            _sseStatus.Text = "SSE stream: offline";
            _batchList.Children.Clear();
            _taskStatus.Text = "Offline. Connect to a local Hollow service to load tasks.";
            _providerStatus.Text = "Offline. Provider settings are unavailable.";
        }
        else
        {
            _taskStatus.Text = "Loading tasks…";
            StartSse(_context.Api, _generation);
            _ = RefreshTasksAsync();
            _ = RefreshProviderAsync();
            _ = RefreshBatchesAsync();
        }
    }

    private void UpdateProfile()
    {
        _connection.Text = _context.Api is null ? "Local service: offline" : "Local service: configured (availability checked on request)";
        _profile.Text = string.IsNullOrWhiteSpace(_context.SelectedProfileId)
            ? "No profile selected. Select a profile to run a task."
            : $"Selected profile: {_context.SelectedProfileName ?? _context.SelectedProfileId} ({_context.SelectedProfileId})";
    }

    private bool IsCurrent(HollowApiClient api, int generation) =>
        _attached && generation == _generation && ReferenceEquals(api, _context.Api);

    private void UpdateControls()
    {
        var connected = _context.Api is not null;
        var hasProfile = !string.IsNullOrWhiteSpace(_context.SelectedProfileId);
        _run.IsEnabled = connected && hasProfile && _providerReady && !_starting && !_providerBusy;
        _runAvailability.Text = !connected
            ? "Connect to a local service to run tasks."
            : !hasProfile
                ? "Select a profile in Workspace & profiles first."
                : !_providerReady
                    ? "Configure a valid model provider endpoint on the local service before running tasks."
                    : "Ready to run on the selected profile.";
        _refresh.IsEnabled = connected && (!_refreshing || !_providerBusy);
        _endpoints.IsEnabled = connected && !_providerBusy && _endpoints.Items.Count > 0;
        _selectEndpoint.IsEnabled = connected && !_providerBusy && _endpoints.SelectedItem is Endpoint;
        foreach (var (button, taskId) in _cancelButtons)
            button.IsEnabled = connected && !_cancelling.Contains(taskId);
    }

    private async Task RefreshTasksAsync()
    {
        var api = _context.Api;
        if (!_attached || api is null) return;
        if (_refreshing) { _refreshAgain = true; return; }
        var generation = _generation;
        var revision = _revision;
        _refreshing = true;
        if (!_hasSnapshot) _taskStatus.Text = "Loading tasks…";
        else if (!_fresh) _taskStatus.Text = "Refreshing task statuses; the list may be out of date…";
        UpdateControls();
        try
        {
            var response = await api.SendAsync("GET", "/tasks");
            var tasks = ParseTasks(response);
            if (!IsCurrent(api, generation) || revision != _revision) return;
            var changed = !SameTasks(_tasks, tasks);
            if (changed) { _tasks.Clear(); _tasks.AddRange(tasks); }
            _hasSnapshot = _fresh = true;
            _taskStatus.Text = $"Updated {DateTime.Now.ToString("t", CultureInfo.CurrentCulture)}. Refreshes every 5 seconds while this screen is open.";
            if (changed || _taskList.Children.Count == 0) RenderTasks();
        }
        catch (Exception ex)
        {
            if (!IsCurrent(api, generation) || revision != _revision) return;
            _fresh = false;
            _taskStatus.Text = $"Could not refresh tasks: {ex.Message}. {(_hasSnapshot ? "Showing last known statuses; they may be stale." : "No task status is available.")} Retry with Refresh.";
        }
        finally
        {
            if (IsCurrent(api, generation))
            {
                _refreshing = false;
                UpdateControls();
                if (_refreshAgain) { _refreshAgain = false; _ = RefreshTasksAsync(); }
            }
        }
    }

    private async Task RefreshProviderAsync()
    {
        var api = _context.Api;
        if (!_attached || api is null || _providerBusy) return;
        var generation = _generation;
        _providerBusy = true;
        _providerReady = false;
        _providerStatus.Text = "Loading provider settings…";
        UpdateControls();
        try
        {
            var node = await api.SendAsync("GET", "/agent/config");
            if (!IsCurrent(api, generation)) return;
            ApplyProvider(node);
            _providerStatus.Text = _providerReady ? "Provider settings loaded from the local service." : "The effective model or provider URL is invalid. Task submission is unavailable.";
        }
        catch (Exception ex)
        {
            if (!IsCurrent(api, generation)) return;
            _provider.Text = "Effective provider unavailable.";
            _endpoints.Items.Clear();
            _providerStatus.Text = $"Could not load provider settings: {ex.Message}. Use Refresh to retry.";
        }
        finally
        {
            if (IsCurrent(api, generation)) { _providerBusy = false; UpdateControls(); }
        }
    }

    private void ApplyProvider(JsonNode? node)
    {
        if (node is not JsonObject obj || obj["endpoints"] is not JsonArray list)
            throw new InvalidOperationException("The service returned an invalid provider configuration");
        var model = RequiredString(obj, "model");
        var baseUrl = RequiredString(obj, "base_url");
        if (obj["has_api_key"] is not JsonValue key || !key.TryGetValue<bool>(out var hasKey))
            throw new InvalidOperationException("The service did not report provider key status");
        var endpoints = new List<Endpoint>();
        foreach (var item in list)
        {
            if (item is not JsonObject ep) throw new InvalidOperationException("The service returned an invalid endpoint");
            endpoints.Add(new Endpoint(RequiredString(ep, "id"), RequiredString(ep, "name"), RequiredString(ep, "model")));
        }
        var activeId = OptionalString(obj, "active_endpoint_id");
        var activeName = endpoints.FirstOrDefault(x => x.Id == activeId)?.Name ?? "unavailable";
        var selected = (_endpoints.SelectedItem as Endpoint)?.Id ?? activeId;
        _provider.Text = $"Active saved endpoint: {activeName}\nEffective model: {model}\nProvider URL: {SafeDisplayUrl(baseUrl)}\nAPI key: {(hasKey ? "configured" : "not configured")}";
        _providerReady = !string.IsNullOrWhiteSpace(model) && Uri.TryCreate(baseUrl, UriKind.Absolute, out var uri) &&
            (uri.Scheme == "http" || uri.Scheme == "https") && !string.IsNullOrWhiteSpace(uri.Host);
        _endpoints.Items.Clear();
        foreach (var endpoint in endpoints) _endpoints.Items.Add(endpoint);
        _endpoints.SelectedItem = endpoints.FirstOrDefault(x => x.Id == selected)
            ?? endpoints.FirstOrDefault(x => x.Id == OptionalString(obj, "active_endpoint_id"));
    }

    // Do not echo URL user-info, queries or fragments that could contain secrets.
    private static string SafeDisplayUrl(string value)
    {
        if (!Uri.TryCreate(value, UriKind.Absolute, out var uri) || (uri.Scheme != "http" && uri.Scheme != "https")) return "Unavailable (invalid URL)";
        var clean = new UriBuilder(uri) { UserName = "", Password = "", Query = "", Fragment = "" };
        return clean.Uri.ToString() + (string.IsNullOrEmpty(uri.UserInfo) && string.IsNullOrEmpty(uri.Query) && string.IsNullOrEmpty(uri.Fragment) ? "" : " (credentials and query hidden)");
    }

    private async Task SelectEndpointAsync()
    {
        var api = _context.Api;
        if (!_attached || api is null || _providerBusy || _endpoints.SelectedItem is not Endpoint endpoint) return;
        var generation = _generation;
        _providerBusy = true;
        _providerReady = false;
        _providerStatus.Text = "Saving endpoint selection…";
        UpdateControls();
        try
        {
            // The merge endpoint preserves every other field and all write-only keys.
            await api.SendAsync("PUT", "/agent/config", new JsonObject { ["active_endpoint_id"] = endpoint.Id });
            if (!IsCurrent(api, generation)) return;
            _providerStatus.Text = "Endpoint selection saved. Refreshing effective settings…";
            try
            {
                var effective = await api.SendAsync("GET", "/agent/config");
                if (!IsCurrent(api, generation)) return;
                ApplyProvider(effective);
                _providerStatus.Text = _providerReady
                    ? "Endpoint selection saved. Environment overrides may still affect the effective provider."
                    : "Selection saved, but the effective model or URL is invalid. Task submission is unavailable.";
            }
            catch (Exception ex)
            {
                if (!IsCurrent(api, generation)) return;
                _provider.Text = "Effective provider unavailable.";
                _endpoints.Items.Clear();
                _providerStatus.Text = $"Selection saved, but effective settings could not be refreshed: {ex.Message}. Use Refresh to retry.";
            }
        }
        catch (Exception ex)
        {
            if (!IsCurrent(api, generation)) return;
            _providerStatus.Text = $"The selection request did not complete: {ex.Message}. It may have been applied; refresh before retrying.";
        }
        finally
        {
            if (IsCurrent(api, generation)) { _providerBusy = false; UpdateControls(); }
        }
    }

    private async Task StartTaskAsync()
    {
        var api = _context.Api;
        var profileId = _context.SelectedProfileId;
        if (!_attached || api is null || string.IsNullOrWhiteSpace(profileId) || !_run.IsEnabled) return;
        var task = _prompt.Text.Trim();
        if (task.Length == 0) { _actionStatus.Text = "Enter a task description."; return; }
        if (Encoding.UTF8.GetByteCount(task) > 4096) { _actionStatus.Text = "The task description must be at most 4,096 UTF-8 bytes."; return; }
        var url = _url.Text.Trim();
        if (url.Length > 0 && (url.Length > 2048 || !Uri.TryCreate(url, UriKind.Absolute, out var parsed) || (parsed.Scheme != "http" && parsed.Scheme != "https")))
        { _actionStatus.Text = "Enter a valid HTTP(S) start URL of at most 2,048 characters, or leave it blank."; return; }
        var stepsText = _maxSteps.Text.Trim();
        int? maxSteps = null;
        if (stepsText.Length > 0)
        {
            if (!int.TryParse(stepsText, NumberStyles.None, CultureInfo.InvariantCulture, out var n) || n < 1 || n > 64)
            { _actionStatus.Text = "Maximum steps must be a whole number from 1 to 64, or blank."; return; }
            maxSteps = n;
        }
        var site = _site.Text.Trim();
        var username = _username.Text;
        var password = _password.Password;
        if ((site.Length > 0 || username.Length > 0 || password.Length > 0) && (site.Length == 0 || username.Length == 0 || password.Length == 0))
        { _actionStatus.Text = "For a site login, complete the site, username and password, or leave all three blank."; return; }
        var siteUrl = site.Contains("://", StringComparison.Ordinal) ? site : "https://" + site;
        if (site.Length > 0 && (!Uri.TryCreate(siteUrl, UriKind.Absolute, out var parsedSite) ||
            (parsedSite.Scheme != "http" && parsedSite.Scheme != "https") || string.IsNullOrWhiteSpace(parsedSite.Host) || !string.IsNullOrEmpty(parsedSite.UserInfo)))
        { _actionStatus.Text = "Enter a valid site host or HTTP(S) URL without embedded credentials."; return; }
        var body = new JsonObject { ["task"] = task };
        if (url.Length > 0) body["url"] = url;
        if (maxSteps.HasValue) body["max_steps"] = maxSteps.Value;
        if (_closureTier.SelectedItem is ComboBoxItem { Tag: string tier }) body["closure_tier"] = tier;
        if (site.Length > 0) body["credentials"] = new JsonArray(new JsonObject { ["site"] = site, ["username"] = username, ["password"] = password });
        var generation = _generation;
        _starting = true;
        _fresh = false;
        _revision++;
        _actionStatus.Text = "Submitting task…";
        UpdateControls();
        try
        {
            var response = await api.SendAsync("POST", $"/profiles/{Uri.EscapeDataString(profileId)}/task", body);
            var created = ParseTask(response);
            if (created.ProfileId != profileId) throw new InvalidOperationException("The returned task belongs to a different profile");
            if (!IsCurrent(api, generation)) return;
            Upsert(created);
            _actionStatus.Text = $"Task accepted by the local service. Current status: {created.State}. The draft remains in the editor.";
        }
        catch (Exception ex)
        {
            if (!IsCurrent(api, generation)) return;
            _actionStatus.Text = $"The task request did not complete: {ex.Message}. It may have been accepted; refresh before retrying.";
        }
        finally
        {
            if (IsCurrent(api, generation))
            {
                _starting = false;
                _revision++;
                _fresh = false;
                UpdateControls();
                _ = RefreshTasksAsync();
            }
        }
    }

    private async Task CancelTaskAsync(TaskView task)
    {
        var api = _context.Api;
        if (!_attached || api is null || !task.IsLive || _cancelling.Contains(task.Id)) return;
        if (MessageBox.Show($"Request cancellation of task {task.Id} on profile {task.ProfileId}? An in-progress step may still finish.", "Cancel local task", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No) != MessageBoxResult.Yes) return;
        var generation = _generation;
        _cancelling.Add(task.Id);
        _revision++;
        _fresh = false;
        _taskActionStatus.Text = "Requesting cancellation…";
        UpdateControls();
        try
        {
            var response = await api.SendAsync("POST", $"/tasks/{Uri.EscapeDataString(task.Id)}/cancel");
            var updated = ParseTask(response);
            if (updated.Id != task.Id) throw new InvalidOperationException("The service returned a different task");
            if (!IsCurrent(api, generation)) return;
            Upsert(updated);
            _taskActionStatus.Text = updated.State switch
            {
                "cancelled" => "The service reports cancellation, but its worker may still be active. Do not reuse the profile until the worker has actually stopped; this API cannot verify that.",
                "done" or "failed" => $"The task had already finished with status {updated.State}; cancellation did not change that status.",
                _ => $"Cancellation requested. Latest service status: {updated.State}. Follow the task status for the outcome."
            };
        }
        catch (Exception ex)
        {
            if (!IsCurrent(api, generation)) return;
            _taskActionStatus.Text = $"The cancellation request did not complete: {ex.Message}. It may have reached the service; refresh to check the task.";
        }
        finally
        {
            if (IsCurrent(api, generation))
            {
                _cancelling.Remove(task.Id);
                _revision++;
                _fresh = false;
                UpdateControls();
                _ = RefreshTasksAsync();
            }
        }
    }

    private void Upsert(TaskView task)
    {
        var index = _tasks.FindIndex(t => t.Id == task.Id);
        if (index < 0) _tasks.Insert(0, task); else _tasks[index] = task;
        _hasSnapshot = true;
        RenderTasks();
    }

    private void RenderTasks()
    {
        _taskList.Children.Clear();
        _cancelButtons.Clear();
        if (_tasks.Count == 0)
        {
            if (_hasSnapshot) _taskList.Children.Add(Paragraph("No local tasks in this service's current history."));
            return;
        }
        foreach (var task in _tasks)
        {
            var section = new StackPanel { Margin = new Thickness(0, 8, 0, 4) };
            var details = new Expander
            {
                Header = $"{task.State.ToUpperInvariant()}  ·  Profile {task.ProfileId}  ·  Task {task.Id}",
                IsExpanded = _expanded.Contains(task.Id)
            };
            AutomationProperties.SetName(details, $"Task {task.Id}, profile {task.ProfileId}, status {task.State}");
            details.Expanded += (_, _) => _expanded.Add(task.Id);
            details.Collapsed += (_, _) => _expanded.Remove(task.Id);
            var content = new StackPanel { Margin = new Thickness(12, 6, 0, 6) };
            content.Children.Add(Paragraph($"Task: {task.Prompt}"));
            content.Children.Add(Paragraph($"Created: {task.CreatedAt}   Updated: {task.UpdatedAt}"));
            if (task.Steps.Count == 0) content.Children.Add(Paragraph(task.IsLive ? "Waiting for the first recorded step." : "No steps recorded."));
            else
            {
                content.Children.Add(Heading("Steps", 14));
                foreach (var step in task.Steps) content.Children.Add(Paragraph($"{step.Index}. {step.Action}: {step.Outcome}"));
            }
            if (!string.IsNullOrEmpty(task.Result)) content.Children.Add(Paragraph($"Result: {task.Result}"));
            if (!string.IsNullOrEmpty(task.Error)) content.Children.Add(Paragraph($"Service detail: {task.Error}"));
            details.Content = content;
            section.Children.Add(details);
            if (task.IsLive)
            {
                if (task.State == "awaiting_human")
                {
                    var gateRow = new WrapPanel { Margin = new Thickness(0, 6, 0, 2) };
                    var noteBox = new TextBox { MinWidth = 260, Margin = new Thickness(0, 0, 8, 4), ToolTip = "Optional 6-digit 2FA code or approval note" };
                    AutomationProperties.SetName(noteBox, $"Operator approval note for task {task.Id}");
                    var resume = new Button { Content = "Approve & Resume (human_gate)", HorizontalAlignment = HorizontalAlignment.Left };
                    resume.Click += async (_, _) => await ResumeTaskAsync(task, noteBox.Text);
                    gateRow.Children.Add(noteBox);
                    gateRow.Children.Add(resume);
                    section.Children.Add(gateRow);
                }

                var steerRow = new WrapPanel { Margin = new Thickness(0, 5, 0, 2) };
                var steerBox = new TextBox { MinWidth = 260, Margin = new Thickness(0, 0, 8, 4), ToolTip = "Inject a mid-flight Live Steer instruction" };
                AutomationProperties.SetName(steerBox, $"Live Steer message for task {task.Id}");
                var steerBtn = new Button { Content = "Live Steer", HorizontalAlignment = HorizontalAlignment.Left };
                steerBtn.Click += async (_, _) =>
                {
                    var msg = steerBox.Text.Trim();
                    if (msg.Length == 0) return;
                    steerBox.Text = "";
                    await NudgeTaskAsync(task, msg);
                };
                var yieldBtn = new Button { Content = "Pause / Yield", HorizontalAlignment = HorizontalAlignment.Left };
                yieldBtn.Click += async (_, _) => await YieldTaskAsync(task);
                var cancel = new Button { Content = "Cancel", HorizontalAlignment = HorizontalAlignment.Left };
                AutomationProperties.SetName(cancel, $"Request cancellation of task {task.Id} on profile {task.ProfileId}");
                cancel.Click += async (_, _) => await CancelTaskAsync(task);
                _cancelButtons.Add((cancel, task.Id));
                steerRow.Children.Add(steerBox);
                steerRow.Children.Add(steerBtn);
                if (task.State != "awaiting_human") steerRow.Children.Add(yieldBtn);
                steerRow.Children.Add(cancel);
                section.Children.Add(steerRow);
            }
            _taskList.Children.Add(section);
        }
        UpdateControls();
    }

    private void StartSse(HollowApiClient api, int generation)
    {
        StopSse();
        var cts = new CancellationTokenSource();
        _sseCts = cts;
        _sseStatus.Text = "SSE stream: connecting to /agent/events…";
        _ = Task.Run(async () =>
        {
            try
            {
                OnUiThread(() => { if (IsCurrent(api, generation)) _sseStatus.Text = "SSE stream: live (/agent/events)"; });
                await foreach (var evt in api.StreamEventsAsync("/agent/events", cts.Token))
                {
                    OnUiThread(() =>
                    {
                        if (!IsCurrent(api, generation)) return;
                        _sseStatus.Text = $"SSE live · {evt.Kind} ({evt.State})" + (string.IsNullOrWhiteSpace(evt.Detail) ? "" : $" — {evt.Detail}");
                        _ = RefreshTasksAsync();
                    });
                }
            }
            catch (OperationCanceledException) { }
            catch
            {
                OnUiThread(() => { if (IsCurrent(api, generation)) _sseStatus.Text = "SSE stream: standby (5s polling active)"; });
            }
        });
    }

    private void StopSse()
    {
        var old = _sseCts;
        _sseCts = null;
        if (old is not null)
        {
            try { old.Cancel(); } catch { }
            old.Dispose();
        }
    }

    private async Task RefreshBatchesAsync()
    {
        var api = _context.Api;
        if (!_attached || api is null) return;
        var generation = _generation;
        try
        {
            var node = await api.ListBatchesAsync();
            if (!IsCurrent(api, generation)) return;
            _batchList.Children.Clear();
            if (node is not JsonArray arr || arr.Count == 0)
            {
                _batchList.Children.Add(Paragraph("No Fleet Batches recorded yet."));
                return;
            }
            foreach (var b in arr.OfType<JsonObject>())
            {
                var name = OptionalString(b, "name") ?? OptionalString(b, "id") ?? "Fleet Batch";
                var state = OptionalString(b, "state") ?? "unknown";
                var total = b["total_partitions"]?.GetValue<int>() ?? 0;
                var ok = b["succeeded_partitions"]?.GetValue<int>() ?? 0;
                var fail = b["failed_partitions"]?.GetValue<int>() ?? 0;
                _batchList.Children.Add(Paragraph($"• {name} — {state.ToUpperInvariant()} ({ok}/{total} succeeded, {fail} failed)"));
            }
        }
        catch { }
    }

    private async Task NudgeTaskAsync(TaskView task, string message)
    {
        var api = _context.Api;
        if (!_attached || api is null) return;
        var generation = _generation;
        _taskActionStatus.Text = "Sending Live Steer note…";
        try
        {
            var response = await api.NudgeTaskAsync(task.Id, message);
            if (!IsCurrent(api, generation)) return;
            if (response is JsonObject) Upsert(ParseTask(response));
            _taskActionStatus.Text = $"Live Steer delivered to task {task.Id}.";
        }
        catch (Exception ex)
        {
            if (IsCurrent(api, generation)) _taskActionStatus.Text = $"Could not send Live Steer: {ex.Message}";
        }
    }

    private async Task YieldTaskAsync(TaskView task)
    {
        var api = _context.Api;
        if (!_attached || api is null) return;
        var generation = _generation;
        _taskActionStatus.Text = "Pausing task for operator takeover…";
        try
        {
            var response = await api.YieldTaskAsync(task.Id, "Operator requested takeover from Windows desktop");
            if (!IsCurrent(api, generation)) return;
            if (response is JsonObject) Upsert(ParseTask(response));
            _taskActionStatus.Text = $"Task {task.Id} yielded to human_gate.";
        }
        catch (Exception ex)
        {
            if (IsCurrent(api, generation)) _taskActionStatus.Text = $"Could not yield task: {ex.Message}";
        }
    }

    private async Task ResumeTaskAsync(TaskView task, string? operatorNote = null)
    {
        var api = _context.Api;
        if (!_attached || api is null || task.State != "awaiting_human") return;
        var generation = _generation;
        _taskActionStatus.Text = "Resuming paused task…";
        try
        {
            var response = await api.ResumeTaskAsync(task.Id, operatorNote);
            var updated = ParseTask(response);
            if (!IsCurrent(api, generation)) return;
            Upsert(updated);
            _taskActionStatus.Text = $"Task resumed (status: {updated.State}).";
        }
        catch (Exception ex)
        {
            if (!IsCurrent(api, generation)) return;
            _taskActionStatus.Text = $"Could not resume task: {ex.Message}";
        }
    }

    // Avoid rebuilding the task tree on an unchanged poll, preserving keyboard focus.
    private static bool SameTasks(IReadOnlyList<TaskView> left, IReadOnlyList<TaskView> right)
    {
        if (left.Count != right.Count) return false;
        for (var i = 0; i < left.Count; i++)
        {
            var a = left[i];
            var b = right[i];
            if (a.Id != b.Id || a.ProfileId != b.ProfileId || a.State != b.State || a.Prompt != b.Prompt ||
                a.CreatedAt != b.CreatedAt || a.UpdatedAt != b.UpdatedAt || a.Result != b.Result || a.Error != b.Error ||
                !a.Steps.SequenceEqual(b.Steps)) return false;
        }
        return true;
    }

    private static List<TaskView> ParseTasks(JsonNode? node)
    {
        if (node is not JsonArray array) throw new InvalidOperationException("The service returned an invalid task list");
        return array.Select(ParseTask).ToList();
    }

    private static TaskView ParseTask(JsonNode? node)
    {
        if (node is not JsonObject obj || obj["steps"] is not JsonArray steps)
            throw new InvalidOperationException("The service returned an invalid task");
        var parsedSteps = new List<StepView>();
        foreach (var item in steps)
        {
            if (item is not JsonObject step || step["index"] is not JsonValue index || !index.TryGetValue<int>(out var number) || step["action"] is not JsonObject action)
                throw new InvalidOperationException("The service returned an invalid task step");
            parsedSteps.Add(new StepView(number, RequiredString(action, "action"), RequiredString(step, "outcome")));
        }
        return new TaskView(RequiredString(obj, "id"), RequiredString(obj, "profile_id"), RequiredString(obj, "state"),
            RequiredString(obj, "task"), RequiredString(obj, "created_at"), RequiredString(obj, "updated_at"),
            OptionalString(obj, "result"), OptionalString(obj, "error"), parsedSteps);
    }

    private static string RequiredString(JsonObject obj, string key) => OptionalString(obj, key)
        ?? throw new InvalidOperationException($"The service response is missing {key}");
    private static string? OptionalString(JsonObject obj, string key) =>
        obj[key] is JsonValue value && value.TryGetValue<string>(out var text) ? text : null;

    private sealed record Endpoint(string Id, string Name, string Model)
    {
        public override string ToString() => $"{Name} · {Model}";
    }
    private sealed record StepView(int Index, string Action, string Outcome);
    private sealed record TaskView(string Id, string ProfileId, string State, string Prompt, string CreatedAt, string UpdatedAt, string? Result, string? Error, List<StepView> Steps)
    {
        public bool IsLive => State is "queued" or "launching" or "running" or "awaiting_human" or "verifying";
        public bool IsKnownTerminal => State is "done" or "failed" or "cancelled" or "detached";
    }
}
