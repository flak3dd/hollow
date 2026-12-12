using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Threading;
using System.Threading.Tasks;
using System.Diagnostics;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Documents;
using System.Windows.Threading;
using Hollow.Core;
using Microsoft.Win32;

namespace Hollow.Windows.Views;

/// <summary>Cookie management and the selected profile's live fingerprint report.</summary>
public sealed class DiagnosticsView : UserControl
{
    private const int MaxImportBytes = 32 * 1024 * 1024;
    private readonly WorkspaceContext _context;
    private readonly DispatcherTimer _runningTimer;
    private CancellationTokenSource _scope = new();
    private int _generation;
    private int _runningVersion;
    private int? _pollingGeneration;
    private int? _runningPort;
    private bool? _running;
    private bool _active;
    private bool _busy;
    private bool _hasCookieList;
    private readonly List<CookieRow> _cookies = new();

    private readonly TextBlock _profileStatus = Text();
    private readonly TextBlock _activity = Text();
    private readonly TextBlock _cookieStatus = Text();
    private readonly TextBlock _importReport = Text();
    private readonly TextBlock _fingerprintStatus = Text();
    private readonly StackPanel _fingerprintDetails = new();
    private readonly TextBlock _coherenceStatus = Text();
    private readonly StackPanel _coherenceDetails = new();
    private readonly TextBox _search = new();
    private readonly ListView _cookieList = new();
    private readonly Button _refresh = Button("Reload cookies");
    private readonly Button _import = Button("Import file…");
    private readonly Button _exportJson = Button("Export JSON…");
    private readonly Button _exportNetscape = Button("Export Netscape…");
    private readonly Button _delete = Button("Delete selected…");
    private readonly Button _clear = Button("Clear all…");
    private readonly Button _purgeWaf = Button("Purge WAF cookies");
    private readonly Button _check = Button("Run fingerprint check");
    private readonly Button _runCoherence = Button("Run 10-gate coherence audit");
    private readonly Button _autoFixCoherence = Button("1-Click Auto-fix");

    public DiagnosticsView(WorkspaceContext context)
    {
        _context = context ?? throw new ArgumentNullException(nameof(context));
        _runningTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(8) };
        _runningTimer.Tick += async (_, _) => await RefreshRunningAsync();
        BuildInterface();
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
        UpdateControls();
    }

    private void BuildInterface()
    {
        var content = new StackPanel { Margin = new Thickness(24) };
        content.Children.Add(Heading("Cookies and fingerprint", 24));
        content.Children.Add(Paragraph("Manage a profile's browser cookies and inspect its most recent fingerprint report. Browser state is checked periodically, so it may change between checks."));
        content.Children.Add(_profileStatus);
        content.Children.Add(_activity);
        AutomationProperties.SetName(_profileStatus, "Selected profile and browser state");
        AutomationProperties.SetName(_activity, "Diagnostic operation status");
        AutomationProperties.SetLiveSetting(_activity, AutomationLiveSetting.Polite);

        var cookies = new StackPanel { Margin = new Thickness(12) };
        cookies.Children.Add(Paragraph("Import, export, inspect, or clear browser cookies. Imports on a stopped profile are encrypted at rest and applied automatically on next launch."));
        var cookieActions = new WrapPanel();
        foreach (var button in new[] { _refresh, _import, _exportJson, _exportNetscape, _purgeWaf, _delete, _clear })
            cookieActions.Children.Add(button);
        cookies.Children.Add(cookieActions);
        cookies.Children.Add(_cookieStatus);
        cookies.Children.Add(_importReport);
        AutomationProperties.SetName(_cookieStatus, "Cookie list status");
        AutomationProperties.SetLiveSetting(_cookieStatus, AutomationLiveSetting.Polite);
        AutomationProperties.SetName(_importReport, "Most recent cookie import result");
        AutomationProperties.SetLiveSetting(_importReport, AutomationLiveSetting.Polite);

        var searchLabel = new Label { Content = "Search name, domain, or path", Target = _search, Padding = new Thickness(0, 8, 0, 3) };
        cookies.Children.Add(searchLabel);
        _search.MinWidth = 220;
        _search.MaxWidth = 500;
        _search.HorizontalAlignment = HorizontalAlignment.Left;
        _search.Margin = new Thickness(0, 0, 0, 8);
        AutomationProperties.SetName(_search, "Search cookies by name, domain, or path");
        _search.TextChanged += (_, _) => ApplyFilter();
        cookies.Children.Add(_search);

        var grid = new GridView();
        grid.Columns.Add(Column("Domain", nameof(CookieRow.Domain), 180));
        grid.Columns.Add(Column("Name", nameof(CookieRow.Name), 170));
        grid.Columns.Add(Column("Path", nameof(CookieRow.Path), 120));
        grid.Columns.Add(Column("Expires", nameof(CookieRow.Expiry), 150));
        grid.Columns.Add(Column("Flags", nameof(CookieRow.Flags), 190));
        _cookieList.View = grid;
        _cookieList.Height = 250;
        _cookieList.SelectionMode = SelectionMode.Single;
        ScrollViewer.SetHorizontalScrollBarVisibility(_cookieList, ScrollBarVisibility.Auto);
        ScrollViewer.SetVerticalScrollBarVisibility(_cookieList, ScrollBarVisibility.Auto);
        VirtualizingPanel.SetIsVirtualizing(_cookieList, true);
        VirtualizingPanel.SetVirtualizationMode(_cookieList, VirtualizationMode.Recycling);
        AutomationProperties.SetName(_cookieList, "Cookies from the last loaded browser jar; values are not displayed");
        _cookieList.SelectionChanged += (_, _) => UpdateControls();
        cookies.Children.Add(_cookieList);
        cookies.Children.Add(Paragraph("Values are hidden here. An export includes all cookie values, not only the filtered rows. The list is a snapshot; reload to see changes."));
        content.Children.Add(new GroupBox { Header = "Browser cookies", Content = cookies, Margin = new Thickness(0, 16, 0, 0) });

        var fingerprint = new StackPanel { Margin = new Thickness(12) };
        fingerprint.Children.Add(Paragraph("The local service attaches to the running browser and evaluates a diagnostic probe in a page. It reports findings without changing browser settings."));
        fingerprint.Children.Add(Paragraph("A report reflects one probe only. Some probe passes may fail without being marked incomplete by the service; even a verified report may be partial. No findings is not a guarantee of anonymity, detection resistance, or complete coverage."));
        fingerprint.Children.Add(_check);
        fingerprint.Children.Add(_fingerprintStatus);
        AutomationProperties.SetName(_fingerprintStatus, "Fingerprint diagnostic status");
        AutomationProperties.SetLiveSetting(_fingerprintStatus, AutomationLiveSetting.Polite);
        fingerprint.Children.Add(_fingerprintDetails);
        content.Children.Add(new GroupBox { Header = "Fingerprint inspector", Content = fingerprint, Margin = new Thickness(0, 16, 0, 0) });

        var coherence = new StackPanel { Margin = new Thickness(12) };
        coherence.Children.Add(Paragraph("Evaluates all 4 coherence pillars (IP/Network, Transport/Wire, Browser/Hardware, Storage/Maturity) and 10 multiplicative veto gates before launch."));
        var coherenceButtons = new WrapPanel();
        coherenceButtons.Children.Add(_runCoherence);
        coherenceButtons.Children.Add(_autoFixCoherence);
        coherence.Children.Add(coherenceButtons);
        coherence.Children.Add(_coherenceStatus);
        coherence.Children.Add(_coherenceDetails);
        content.Children.Add(new GroupBox { Header = "4-Pillar · 10-Gate Coherence Matrix", Content = coherence, Margin = new Thickness(0, 16, 0, 0) });

        Content = new ScrollViewer { Content = content, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };

        _refresh.Click += async (_, _) => await LoadCookiesAsync();
        _import.Click += async (_, _) => await ImportAsync();
        _exportJson.Click += async (_, _) => await ExportAsync("json");
        _exportNetscape.Click += async (_, _) => await ExportAsync("netscape");
        _purgeWaf.Click += async (_, _) => await PurgeWafCookiesAsync();
        _delete.Click += async (_, _) => await DeleteAsync();
        _clear.Click += async (_, _) => await ClearAsync();
        _check.Click += async (_, _) => await CheckFingerprintAsync();
        _runCoherence.Click += async (_, _) => await RunCoherenceAuditAsync();
        _autoFixCoherence.Click += async (_, _) => await AutoFixCoherenceAsync();
        AutomationProperties.SetHelpText(_delete, "Deletes matching name and domain across all paths, not just the selected row.");
        AutomationProperties.SetHelpText(_import, "Imports a Netscape or JSON cookie file. Maximum file size is 32 MiB.");
        AutomationProperties.SetHelpText(_exportJson, "Exports the complete jar including sensitive cookie values.");
        AutomationProperties.SetHelpText(_exportNetscape, "Exports the complete jar including sensitive cookie values.");
    }

    private static TextBlock Text() => new() { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 5, 0, 0) };
    private static TextBlock Paragraph(string value) => new() { Text = value, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 4, 0, 6) };
    private static TextBlock Heading(string value, double size) => new() { Text = value, FontSize = size, FontWeight = FontWeights.SemiBold, TextWrapping = TextWrapping.Wrap };
    private static Button Button(string value) => new() { Content = value, Padding = new Thickness(10, 6, 10, 6), Margin = new Thickness(0, 4, 8, 4), HorizontalAlignment = HorizontalAlignment.Left };
    private static GridViewColumn Column(string title, string property, double width) => new() { Header = title, Width = width, DisplayMemberBinding = new Binding(property) };

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        if (_active) return;
        _active = true;
        _context.ConnectionChanged += OnContextChanged;
        _context.SelectionChanged += OnContextChanged;
        ResetScope();
        _runningTimer.Start();
        _ = RefreshRunningAsync();
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        if (!_active) return;
        _active = false;
        _runningTimer.Stop();
        _context.ConnectionChanged -= OnContextChanged;
        _context.SelectionChanged -= OnContextChanged;
        ResetScope();
    }

    private void OnContextChanged(object? sender, EventArgs e)
    {
        if (!Dispatcher.CheckAccess())
        {
            Dispatcher.BeginInvoke(new Action(() => OnContextChanged(sender, e)));
            return;
        }
        if (!_active) return;
        ResetScope();
        _ = RefreshRunningAsync();
    }

    private void ResetScope()
    {
        _generation++;
        _scope.Cancel();
        _scope.Dispose();
        _scope = new CancellationTokenSource();
        _pollingGeneration = null;
        _running = null;
        _runningPort = null;
        _runningVersion++;
        _busy = false;
        _hasCookieList = false;
        _cookies.Clear();
        _search.Text = "";
        _cookieList.ItemsSource = null;
        _cookieStatus.Text = "Cookies have not been loaded.";
        _importReport.Text = "";
        _fingerprintStatus.Text = "Not checked.";
        _fingerprintDetails.Children.Clear();
        _coherenceStatus.Text = "Not audited yet.";
        _coherenceDetails.Children.Clear();
        _activity.Text = "";
        UpdateControls();
    }

    // A polling failure makes the live state unknown and hides old live data.
    // Checking the debug port also invalidates data if a browser was restarted.
    private async Task RefreshRunningAsync()
    {
        var id = _context.SelectedProfileId;
        var api = _context.Api;
        var generation = _generation;
        if (!_active || api is null || string.IsNullOrEmpty(id) || _pollingGeneration == generation) return;
        _pollingGeneration = generation;
        try
        {
            var response = await api.SendAsync("GET", "/running", cancellationToken: _scope.Token);
            if (!IsCurrent(generation)) return;
            if (response is not JsonObject running) throw new InvalidDataException();
            if (!running.TryGetPropertyValue(id, out var portNode))
            {
                SetRunning(false, null);
            }
            else if (portNode is JsonValue portValue && portValue.TryGetValue<int>(out var port) && port > 0 && port <= 65535)
            {
                SetRunning(true, port);
            }
            else throw new InvalidDataException();
        }
        catch (OperationCanceledException)
        {
            if (IsCurrent(generation)) SetRunning(null, null);
        }
        catch (Exception)
        {
            if (IsCurrent(generation)) SetRunning(null, null);
        }
        finally
        {
            if (_pollingGeneration == generation) _pollingGeneration = null;
            if (IsCurrent(generation)) UpdateControls();
        }
    }

    private void SetRunning(bool? running, int? port)
    {
        if (_running == running && _runningPort == port)
        {
            if (running is null)
            {
                _cookieStatus.Text = "Browser state could not be confirmed. Live cookies are unavailable until it can be checked.";
                _fingerprintStatus.Text = "Browser state could not be confirmed; no live report is shown.";
            }
            return;
        }
        _running = running;
        _runningPort = port;
        _runningVersion++;
        _cookies.Clear();
        _hasCookieList = false;
        _cookieList.ItemsSource = null;
        _fingerprintDetails.Children.Clear();
        if (running == true)
        {
            _cookieStatus.Text = "Browser running. Reload cookies to inspect the current jar.";
            _fingerprintStatus.Text = "Not checked for this browser session.";
        }
        else if (running == false)
        {
            _cookieStatus.Text = "Browser stopped. Live cookies are unavailable; imports can be staged for the next launch.";
            _fingerprintStatus.Text = "Browser stopped. Launch the profile before running a check.";
        }
        else
        {
            _cookieStatus.Text = "Browser state could not be confirmed. Live cookies are hidden until it can be checked.";
            _fingerprintStatus.Text = "Browser state could not be confirmed; no live report is shown.";
        }
        UpdateControls();
    }

    private bool IsCurrent(int generation) => _active && generation == _generation;
    private bool IsCurrent(Request request, bool live = false) => IsCurrent(request.Generation) &&
        (!live || (_running == true && request.RunningVersion == _runningVersion));

    private void UpdateControls()
    {
        var connected = _active && _context.Api is not null;
        var selected = connected && !string.IsNullOrEmpty(_context.SelectedProfileId);
        var live = selected && _running == true;
        var available = selected && !_busy;
        _profileStatus.Text = !connected ? "Offline — connect to a local Hollow service." :
            !selected ? "No profile selected — select a profile to continue." :
            $"Profile: {_context.SelectedProfileName ?? _context.SelectedProfileId} · " +
            (_running == true ? "Browser running (last checked)" : _running == false ? "Browser stopped (last checked)" : "Browser state unknown or checking");
        _refresh.IsEnabled = available && live;
        _import.IsEnabled = available;
        _exportJson.IsEnabled = available && live;
        _exportNetscape.IsEnabled = available && live;
        _clear.IsEnabled = available && live;
        _delete.IsEnabled = available && live && _cookieList.SelectedItem is CookieRow;
        _check.IsEnabled = available && live;
        _purgeWaf.IsEnabled = available;
        _runCoherence.IsEnabled = available;
        _autoFixCoherence.IsEnabled = available;
        _search.IsEnabled = live && _hasCookieList;
        _cookieList.IsEnabled = live && _hasCookieList && !_busy;
    }

    private async Task PurgeWafCookiesAsync()
    {
        var api = _context.Api;
        var id = _context.SelectedProfileId;
        if (api is null || string.IsNullOrEmpty(id) || _busy) return;
        _busy = true; UpdateControls();
        try
        {
            var node = await api.PurgeWafCookiesAsync(id, _scope.Token);
            var count = (node?["purged"] as JsonArray)?.Count ?? 0;
            _activity.Text = $"Purged {count} stale WAF clearance cookie(s) while preserving login cookies.";
            _context.Report(_activity.Text);
        }
        catch (Exception ex) { _activity.Text = "WAF purge failed: " + SafeError(ex); }
        finally { _busy = false; UpdateControls(); }
    }

    private async Task RunCoherenceAuditAsync()
    {
        var api = _context.Api;
        var id = _context.SelectedProfileId;
        if (api is null || string.IsNullOrEmpty(id) || _busy) return;
        _busy = true; _coherenceStatus.Text = "Running 10-gate coherence audit…"; UpdateControls();
        try
        {
            var report = await api.GetCoherenceAsync(id, _scope.Token);
            RenderCoherence(report);
        }
        catch (Exception ex) { _coherenceStatus.Text = "Coherence audit failed: " + SafeError(ex); }
        finally { _busy = false; UpdateControls(); }
    }

    private async Task AutoFixCoherenceAsync()
    {
        var api = _context.Api;
        var id = _context.SelectedProfileId;
        if (api is null || string.IsNullOrEmpty(id) || _busy) return;
        _busy = true; _coherenceStatus.Text = "Applying 1-click Auto-fix…"; UpdateControls();
        try
        {
            var fix = await api.AutoFixCoherenceAsync(id, _scope.Token);
            RenderCoherence(fix.Report);
            _activity.Text = $"Auto-fixed coherence: {fix.BeforeScore:0} → {fix.AfterScore:0}/100 (purged {fix.PurgedWafTokens} WAF cookies).";
            _context.Report(_activity.Text);
        }
        catch (Exception ex) { _coherenceStatus.Text = "Auto-fix failed: " + SafeError(ex); }
        finally { _busy = false; UpdateControls(); }
    }

    private void RenderCoherence(CoherenceAuditSummary report)
    {
        _coherenceStatus.Text = $"{report.Band.ToUpperInvariant()} · {report.Score:0}/100  |  IP {report.IpNetwork:0} · Wire {report.TransportWire:0} · HW {report.BrowserHardware:0} · Storage {report.StorageMaturity:0}  |  Crowd similarity {report.CrowdSimilarityPct:0.0}%";
        _coherenceDetails.Children.Clear();
        if (!string.IsNullOrWhiteSpace(report.ShortReport))
            _coherenceDetails.Children.Add(Paragraph(report.ShortReport));
        AddCleanIpBlock(_coherenceDetails, report.CleanIp);
        foreach (var g in report.Gates)
        {
            var rem = string.IsNullOrWhiteSpace(g.Remedy) ? "" : $" → {g.Remedy}";
            _coherenceDetails.Children.Add(Paragraph($"[{g.Status.ToUpperInvariant()}] {g.Name} (×{g.Multiplier:0.00}): {g.Summary}{rem}"));
        }
    }

    private Request? StartRequest(string activity, bool requiresRunning)
    {
        if (_busy || !_active || _context.Api is null || string.IsNullOrEmpty(_context.SelectedProfileId) || (requiresRunning && _running != true)) return null;
        var request = new Request(_context.Api, _context.SelectedProfileId, _generation, _runningVersion, _scope.Token);
        _busy = true;
        _activity.Text = activity;
        UpdateControls();
        return request;
    }

    private void FinishRequest(Request request)
    {
        if (!IsCurrent(request.Generation)) return;
        _busy = false;
        _activity.Text = "";
        UpdateControls();
    }

    private sealed record Request(HollowApiClient Api, string ProfileId, int Generation, int RunningVersion, CancellationToken Token)
    {
        public string Path => "/profiles/" + Uri.EscapeDataString(ProfileId);
    }

    private async Task LoadCookiesAsync()
    {
        var request = StartRequest("Loading browser cookies…", true);
        if (request is null) return;
        _cookies.Clear();
        _hasCookieList = false;
        _cookieList.ItemsSource = null;
        _cookieStatus.Text = "Loading browser cookies…";
        try
        {
            await ReadCookieListAsync(request);
        }
        catch (OperationCanceledException)
        {
            if (IsCurrent(request, true)) _cookieStatus.Text = "Cookie loading was interrupted or timed out. Reload to try again.";
        }
        catch (Exception ex)
        {
            if (IsCurrent(request, true))
            {
                HandleStopped(ex);
                _cookieStatus.Text = "Could not load cookies. " + SafeError(ex);
            }
        }
        finally { FinishRequest(request); }
    }

    private async Task ReadCookieListAsync(Request request)
    {
        var response = await request.Api.SendAsync("GET", request.Path + "/cookies", cancellationToken: request.Token);
        if (!IsCurrent(request, true)) return;
        if (response is not JsonArray array) throw new InvalidDataException();
        var rows = new List<CookieRow>();
        foreach (var entry in array)
        {
            if (entry is not JsonObject item) throw new InvalidDataException();
            // Do not retain or display the sensitive value field.
            var name = RequiredString(item, "name");
            var domain = RequiredString(item, "domain");
            var path = RequiredString(item, "path");
            var session = RequiredBool(item, "session");
            var secure = RequiredBool(item, "secure");
            var httpOnly = RequiredBool(item, "httpOnly");
            var hostOnly = RequiredBool(item, "hostOnly");
            var sameSite = RequiredString(item, "sameSite");
            var expiry = session ? "Session" : FormatExpiry(item["expirationDate"]);
            var flags = new List<string>();
            if (secure) flags.Add("Secure");
            if (httpOnly) flags.Add("HttpOnly");
            flags.Add(hostOnly ? "Host only" : "Domain");
            if (sameSite != "unspecified") flags.Add("SameSite: " + sameSite);
            rows.Add(new CookieRow(domain, name, path, expiry, string.Join(" · ", flags)));
        }
        _cookies.Clear();
        _cookies.AddRange(rows.OrderBy(c => c.Domain, StringComparer.OrdinalIgnoreCase).ThenBy(c => c.Name, StringComparer.OrdinalIgnoreCase));
        _hasCookieList = true;
        ApplyFilter();
    }

    private void ApplyFilter()
    {
        if (!_hasCookieList || _running != true)
        {
            _cookieList.ItemsSource = null;
            return;
        }
        var term = _search.Text.Trim();
        var matches = _cookies.Where(c => term.Length == 0 ||
            c.Name.Contains(term, StringComparison.OrdinalIgnoreCase) ||
            c.Domain.Contains(term, StringComparison.OrdinalIgnoreCase) ||
            c.Path.Contains(term, StringComparison.OrdinalIgnoreCase)).ToList();
        _cookieList.ItemsSource = matches;
        _cookieStatus.Text = _cookies.Count == 0 ? "No cookies were returned by the running browser." :
            matches.Count == 0 ? $"No matching cookies. {_cookies.Count} cookies were last loaded." :
            $"Last loaded: {_cookies.Count} cookies; {matches.Count} shown. Reload for current data.";
        UpdateControls();
    }

    private sealed record CookieRow(string Domain, string Name, string Path, string Expiry, string Flags);

    private async Task ImportAsync()
    {
        var generation = _generation;
        var dialog = new OpenFileDialog { Title = "Choose a cookie file", Filter = "Cookie files (*.json;*.txt)|*.json;*.txt|All files (*.*)|*.*", Multiselect = false, CheckFileExists = true };
        if (ShowDialog(dialog) != true || !IsCurrent(generation)) return;
        if (!Confirm("Import cookies?", "Import the selected file into this profile? Existing cookies may be replaced. If the browser is stopped, accepted entries are staged for its next launch.")) return;
        if (!IsCurrent(generation)) return;
        var request = StartRequest("Reading and importing cookies…", false);
        if (request is null) return;
        byte[]? bytes = null;
        _importReport.Text = "Importing; waiting for the service response…";
        try
        {
            bytes = await ReadImportFileAsync(dialog.FileName, request.Token);
            if (!IsCurrent(request)) return;
            var responseBytes = await request.Api.SendRawAsync("POST", request.Path + "/cookies/import", bytes, "application/octet-stream", request.Token);
            if (!IsCurrent(request)) return;
            JsonNode? response;
            try { response = JsonNode.Parse(responseBytes); }
            finally { Array.Clear(responseBytes, 0, responseBytes.Length); }
            if (response is not JsonObject result || result["cookies"] is not JsonArray accepted || result["skipped"] is not JsonArray skipped)
                throw new InvalidDataException();
            var staged = RequiredBool(result, "staged");
            var lines = new List<string>
            {
                staged ? "Import staged for the next launch; the browser has not yet applied it." : $"Import response: {accepted.Count} cookies accepted by the browser.",
                $"{skipped.Count} entries skipped."
            };
            foreach (var entry in skipped.Take(25))
            {
                if (entry is not JsonObject skip) throw new InvalidDataException();
                var line = OptionalString(skip, "line");
                var name = OptionalString(skip, "name");
                var reason = RequiredString(skip, "reason");
                lines.Add((line is null ? "" : "Line " + line + ": ") + (name is null ? "" : name + " — ") + Limit(reason, 500));
            }
            if (skipped.Count > 25) lines.Add("Additional skipped entries are not shown.");
            _importReport.Text = string.Join("\n", lines);
            InvalidateCookies("The import may have changed the jar. Reload cookies to inspect it.");
        }
        catch (OperationCanceledException)
        {
            if (IsCurrent(request))
            {
                InvalidateCookies("Import was interrupted; some cookies may already have changed. Reload to check.");
                _importReport.Text = "Import was interrupted or timed out; its outcome is unknown.";
            }
        }
        catch (Exception ex)
        {
            if (IsCurrent(request))
            {
                InvalidateCookies("The import did not complete; some cookies may already have changed. Reload to check.");
                _importReport.Text = "Import could not be completed. " + SafeError(ex);
            }
        }
        finally
        {
            if (bytes is not null) Array.Clear(bytes, 0, bytes.Length);
            FinishRequest(request);
        }
    }

    // The length is checked before allocation and no more than 32 MiB is ever read.
    // On Windows FileShare.Read prevents another process from changing the open file.
    private static async Task<byte[]> ReadImportFileAsync(string path, CancellationToken token)
    {
        await using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read, 81920, FileOptions.Asynchronous | FileOptions.SequentialScan);
        var length = stream.Length;
        if (length > MaxImportBytes) throw new ImportTooLargeException();
        var bytes = new byte[(int)length];
        try
        {
            var offset = 0;
            while (offset < bytes.Length)
            {
                var count = await stream.ReadAsync(bytes.AsMemory(offset, bytes.Length - offset), token);
                if (count == 0) throw new IOException("The file changed while reading.");
                offset += count;
            }
            if (stream.Length != length) throw new IOException("The file changed while reading.");
            return bytes;
        }
        catch
        {
            Array.Clear(bytes, 0, bytes.Length);
            throw;
        }
    }

    private async Task ExportAsync(string format)
    {
        var generation = _generation;
        if (!Confirm("Export sensitive cookies?", "The exported file contains cookie values and may grant access to signed-in accounts. Store it securely and share it only with trusted recipients. A temporary file may remain if the app closes unexpectedly. Continue?")) return;
        if (!IsCurrent(generation)) return;
        var json = format == "json";
        var dialog = new SaveFileDialog
        {
            Title = "Export all browser cookies",
            FileName = json ? "cookies.json" : "cookies.txt",
            Filter = json ? "JSON files (*.json)|*.json" : "Netscape text files (*.txt)|*.txt",
            DefaultExt = json ? ".json" : ".txt",
            AddExtension = true,
            OverwritePrompt = true
        };
        if (ShowDialog(dialog) != true || !IsCurrent(generation)) return;
        var request = StartRequest("Exporting cookies…", true);
        if (request is null) return;
        byte[]? bytes = null;
        try
        {
            bytes = await request.Api.SendRawAsync("GET", request.Path + "/cookies/export?format=" + format, cancellationToken: request.Token);
            if (!IsCurrent(request, true)) return;
            // Reconfirm an existing target after downloading; a new target is never overwritten.
            var overwrite = File.Exists(dialog.FileName);
            if (overwrite && !Confirm("Replace existing file?", "The selected file already exists. Replace it with the sensitive cookie export?")) return;
            if (!IsCurrent(request, true)) return;
            await WriteExportAsync(dialog.FileName, bytes, overwrite, request.Token);
            if (IsCurrent(request, true)) _cookieStatus.Text = "Cookie export saved. Keep the file secure; it contains session credentials.";
        }
        catch (OperationCanceledException)
        {
            if (IsCurrent(request, true)) _cookieStatus.Text = "Cookie export was interrupted or timed out; try again.";
        }
        catch (ExportCleanupException ex)
        {
            var warning = SafeError(ex);
            if (IsCurrent(request)) _cookieStatus.Text = "Could not complete cookie export. " + warning;
            else ShowWarning("Sensitive temporary file", warning);
        }
        catch (Exception ex)
        {
            if (IsCurrent(request, true))
            {
                HandleStopped(ex);
                _cookieStatus.Text = "Could not export cookies. " + SafeError(ex);
            }
        }
        finally
        {
            if (bytes is not null) Array.Clear(bytes, 0, bytes.Length);
            FinishRequest(request);
        }
    }

    private static async Task WriteExportAsync(string path, byte[] bytes, bool overwrite, CancellationToken token)
    {
        var directory = Path.GetDirectoryName(Path.GetFullPath(path)) ?? throw new IOException();
        var temporary = Path.Combine(directory, ".hollow-cookie-" + Guid.NewGuid().ToString("N") + ".tmp");
        var created = false;
        try
        {
            await using (var stream = new FileStream(temporary, FileMode.CreateNew, FileAccess.Write, FileShare.None, 81920, FileOptions.Asynchronous))
            {
                created = true;
                await stream.WriteAsync(bytes.AsMemory(), token);
                await stream.FlushAsync(token);
            }
            token.ThrowIfCancellationRequested();
            File.Move(temporary, path, overwrite);
            created = false;
        }
        finally
        {
            try { if (created) File.Delete(temporary); }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or System.Security.SecurityException)
            {
                throw new ExportCleanupException(temporary);
            }
        }
    }

    private async Task DeleteAsync()
    {
        if (_cookieList.SelectedItem is not CookieRow cookie) return;
        var generation = _generation;
        var runningVersion = _runningVersion;
        if (!Confirm("Delete matching cookies?", $"Delete cookies named “{cookie.Name}” for “{cookie.Domain}” across all paths and host/domain forms? This may sign you out.")) return;
        if (!IsCurrent(generation) || runningVersion != _runningVersion) return;
        var request = StartRequest("Deleting matching cookies…", true);
        if (request is null) return;
        try
        {
            await request.Api.SendAsync("POST", request.Path + "/cookies/delete", new JsonObject { ["name"] = cookie.Name, ["domain"] = cookie.Domain }, request.Token);
            if (!IsCurrent(request, true)) return;
            await RefreshAfterMutationAsync(request, "Delete request completed");
        }
        catch (OperationCanceledException)
        {
            if (IsCurrent(request, true)) InvalidateCookies("Delete was interrupted or timed out; matching cookies may already have changed. Reload to check.");
        }
        catch (Exception ex)
        {
            if (IsCurrent(request, true))
            {
                HandleStopped(ex);
                InvalidateCookies("Delete did not complete; some matching cookies may already have changed. " + SafeError(ex));
            }
        }
        finally { FinishRequest(request); }
    }

    private async Task ClearAsync()
    {
        var generation = _generation;
        var runningVersion = _runningVersion;
        if (!Confirm("Clear all cookies?", "Remove every cookie from the running browser? This can sign you out of all sites. Staged imports are not cleared by this operation.")) return;
        if (!IsCurrent(generation) || runningVersion != _runningVersion) return;
        var request = StartRequest("Clearing browser cookies…", true);
        if (request is null) return;
        try
        {
            await request.Api.SendRawAsync("DELETE", request.Path + "/cookies", cancellationToken: request.Token);
            if (!IsCurrent(request, true)) return;
            await RefreshAfterMutationAsync(request, "Clear request completed");
        }
        catch (OperationCanceledException)
        {
            if (IsCurrent(request, true)) InvalidateCookies("Clear was interrupted or timed out; the jar may already have changed. Reload to check.");
        }
        catch (Exception ex)
        {
            if (IsCurrent(request, true))
            {
                HandleStopped(ex);
                InvalidateCookies("Clear did not complete; the jar may already have changed. " + SafeError(ex));
            }
        }
        finally { FinishRequest(request); }
    }

    private async Task RefreshAfterMutationAsync(Request request, string success)
    {
        InvalidateCookies(success + "; refreshing the jar…");
        try
        {
            await ReadCookieListAsync(request);
            if (IsCurrent(request, true)) _cookieStatus.Text = success + ". " + _cookieStatus.Text;
        }
        catch (OperationCanceledException)
        {
            if (IsCurrent(request, true)) InvalidateCookies(success + ", but refreshing the jar was interrupted or timed out.");
        }
        catch (Exception ex)
        {
            if (IsCurrent(request, true))
            {
                HandleStopped(ex);
                InvalidateCookies(success + ", but the jar could not be refreshed. " + SafeError(ex));
            }
        }
    }

    private void InvalidateCookies(string message)
    {
        _cookies.Clear();
        _hasCookieList = false;
        _cookieList.ItemsSource = null;
        _cookieStatus.Text = message;
        UpdateControls();
    }

    private async Task CheckFingerprintAsync()
    {
        var request = StartRequest("Checking the running browser…", true);
        if (request is null) return;
        _fingerprintDetails.Children.Clear();
        _fingerprintStatus.Text = "Checking; the previous report is hidden.";
        try
        {
            var response = await request.Api.SendAsync("POST", request.Path + "/fingerprint", cancellationToken: request.Token);
            if (!IsCurrent(request, true)) return;
            if (response is not JsonObject report || report["findings"] is not JsonArray findings) throw new InvalidDataException();
            var verified = RequiredBool(report, "verified");
            // Validate before describing an empty report as having no findings.
            var rendered = new List<string>();
            foreach (var entry in findings)
            {
                if (entry is not JsonObject finding) throw new InvalidDataException();
                var parts = new List<string> { RequiredString(finding, "severity").ToUpperInvariant() + " — " + RequiredString(finding, "summary"), "Check: " + RequiredString(finding, "check") };
                foreach (var key in new[] { "observed", "expected", "remedy" })
                {
                    var value = OptionalString(finding, key);
                    if (value is not null) parts.Add(char.ToUpperInvariant(key[0]) + key.Substring(1) + ": " + value);
                }
                rendered.Add(string.Join("\n", parts));
            }
            _fingerprintStatus.Text = !verified ? "Probe incomplete — the browser was not verified; results may be incomplete." :
                findings.Count == 0 ? "No inconsistencies reported in the most recent probe." : $"{findings.Count} findings reported in the most recent probe.";
            if (report["snapshot"] is JsonObject snapshot)
            {
                _fingerprintDetails.Children.Add(Heading("Browser snapshot", 16));
                AddSnapshotLine(snapshot, "Platform", "platform");
                AddSnapshotLine(snapshot, "User agent", "user_agent");
                AddSnapshotLine(snapshot, "CPU concurrency", "hardware_concurrency");
                AddSnapshotLine(snapshot, "Device memory", "device_memory");
                AddSnapshotLine(snapshot, "WebGL vendor", "webgl_vendor");
                AddSnapshotLine(snapshot, "WebGL renderer", "webgl_renderer");
                AddSnapshotLine(snapshot, "Screen width", "screen_width");
                AddSnapshotLine(snapshot, "Screen height", "screen_height");
                AddSnapshotLine(snapshot, "Languages", "languages");
            }
            if (rendered.Count > 0)
            {
                _fingerprintDetails.Children.Add(Heading("Findings", 16));
                foreach (var finding in rendered) _fingerprintDetails.Children.Add(Paragraph(finding));
            }
            if (report["cleanip"] is JsonObject cleanip)
                AddCleanIpBlock(_fingerprintDetails, HollowCatalog.ParseCleanIp(cleanip));
            _fingerprintDetails.Children.Add(Paragraph("This is a point-in-time diagnostic, not a guarantee of anonymity or detection resistance."));
        }
        catch (OperationCanceledException)
        {
            if (IsCurrent(request, true)) _fingerprintStatus.Text = "The check was interrupted or timed out; no report is available.";
        }
        catch (Exception ex)
        {
            if (IsCurrent(request, true))
            {
                HandleStopped(ex);
                _fingerprintDetails.Children.Clear();
                _fingerprintStatus.Text = "No report available. " + SafeError(ex);
            }
        }
        finally { FinishRequest(request); }
    }

    private static void AddCleanIpBlock(StackPanel host, CleanIpAssessmentSummary? assessment)
    {
        if (assessment is null) return;
        var status = assessment.Status.ToLowerInvariant();
        var label = status switch
        {
            "pass" => "Pass",
            "warn" => "Warn",
            "fail" => "Fail",
            _ => "Unknown"
        };
        var headline = "cleanip.io · " + label;
        if (assessment.Score is int score) headline += $" · {score}/100";
        if (!string.IsNullOrWhiteSpace(assessment.Grade)) headline += " · " + assessment.Grade;
        host.Children.Add(Heading(headline, 14));
        if (!string.IsNullOrWhiteSpace(assessment.Summary))
            host.Children.Add(Paragraph(assessment.Summary));
        if (!string.IsNullOrWhiteSpace(assessment.FlagsSummary))
            host.Children.Add(Paragraph(assessment.FlagsSummary));
        if (CleanIpReportUri(assessment.ReportUrl) is Uri uri)
        {
            var text = string.IsNullOrWhiteSpace(assessment.Ip)
                ? "Open cleanip.io report"
                : "Open cleanip.io report for " + assessment.Ip;
            var link = new Hyperlink(new Run(text)) { NavigateUri = uri };
            link.RequestNavigate += (_, e) =>
            {
                if (CleanIpReportUri(e.Uri.AbsoluteUri) is null) return;
                Process.Start(new ProcessStartInfo(e.Uri.AbsoluteUri) { UseShellExecute = true });
                e.Handled = true;
            };
            var block = new TextBlock(link) { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 4, 0, 6) };
            host.Children.Add(block);
        }
    }

    private static Uri? CleanIpReportUri(string? raw)
    {
        if (string.IsNullOrWhiteSpace(raw)) return null;
        if (!Uri.TryCreate(raw, UriKind.Absolute, out var uri)) return null;
        if (uri.Scheme != Uri.UriSchemeHttps) return null;
        if (!string.Equals(uri.Host, "cleanip.io", StringComparison.OrdinalIgnoreCase)) return null;
        return uri;
    }

    private void AddSnapshotLine(JsonObject snapshot, string label, string key)
    {
        var value = snapshot[key];
        string text;
        if (value is JsonArray array) text = array.Count == 0 ? "None reported" : string.Join(", ", array.Select(ScalarText));
        else text = value is null ? "Not reported" : ScalarText(value);
        _fingerprintDetails.Children.Add(Paragraph(label + ": " + text));
    }

    private static string ScalarText(JsonNode? value)
    {
        if (value is null) return "Not reported";
        if (value is JsonValue scalar && scalar.TryGetValue<string>(out var text)) return text;
        return value.ToJsonString();
    }

    private static string RequiredString(JsonObject item, string key) =>
        item[key] is JsonValue value && value.TryGetValue<string>(out var text) ? text : throw new InvalidDataException();
    private static bool RequiredBool(JsonObject item, string key) =>
        item[key] is JsonValue value && value.TryGetValue<bool>(out var result) ? result : throw new InvalidDataException();
    private static string? OptionalString(JsonObject item, string key) => item[key] is null ? null : ScalarText(item[key]);
    private static string Limit(string value, int max) => value.Length <= max ? value : value.Substring(0, max) + "…";
    private static string FormatExpiry(JsonNode? node)
    {
        if (node is not JsonValue value || !value.TryGetValue<long>(out var seconds)) return "Not reported";
        try { return DateTimeOffset.FromUnixTimeSeconds(seconds).ToLocalTime().ToString("g", CultureInfo.CurrentCulture); }
        catch (ArgumentOutOfRangeException) { return "Invalid expiry"; }
    }

    private void HandleStopped(Exception error)
    {
        if (error is HollowApiException { StatusCode: 409 }) SetRunning(false, null);
    }

    // Do not echo exception or server messages: a parser error can contain cookie data.
    private static string SafeError(Exception error) => error switch
    {
        ImportTooLargeException => "The file exceeds the 32 MiB limit.",
        HollowApiException { StatusCode: 409 } => "The browser is not running. Launch the profile and try again.",
        HollowApiException { StatusCode: 400 } => "The service rejected the request or file.",
        HollowApiException { StatusCode: 404 } => "The profile or endpoint was not found.",
        HollowApiException { StatusCode: 413 } => "The service rejected the file as too large.",
        HollowApiException { StatusCode: 401 or 403 } => "The local service denied access; reconnect and try again.",
        HollowApiException { StatusCode: 501 } => "This operation is not supported by the connected service.",
        InvalidDataException or JsonException => "The service returned an unexpected response.",
        ExportCleanupException cleanup => "A sensitive temporary file may remain at " + cleanup.FilePath + ". Remove it securely.",
        UnauthorizedAccessException => "The selected file could not be accessed.",
        IOException => "A local file could not be read or written.",
        _ => "Check the connection and try again."
    };

    private sealed class ImportTooLargeException : Exception { }
    private sealed class ExportCleanupException(string filePath) : Exception
    {
        public string FilePath { get; } = filePath;
    }

    private void ShowWarning(string title, string message)
    {
        var owner = Window.GetWindow(this);
        if (owner is null) MessageBox.Show(message, title, MessageBoxButton.OK, MessageBoxImage.Warning);
        else MessageBox.Show(owner, message, title, MessageBoxButton.OK, MessageBoxImage.Warning);
    }

    private bool Confirm(string title, string message)
    {
        var owner = Window.GetWindow(this);
        return (owner is null
            ? MessageBox.Show(message, title, MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No)
            : MessageBox.Show(owner, message, title, MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No)) == MessageBoxResult.Yes;
    }

    private bool? ShowDialog(CommonDialog dialog)
    {
        var owner = Window.GetWindow(this);
        return owner is null ? dialog.ShowDialog() : dialog.ShowDialog(owner);
    }
}
