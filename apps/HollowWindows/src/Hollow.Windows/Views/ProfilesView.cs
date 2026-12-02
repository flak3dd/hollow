using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Globalization;
using System.Linq;
using System.Runtime.CompilerServices;
using System.Text;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;
using Hollow.Core;

namespace Hollow.Windows.Views;

/// <summary>Workspace profiles and a local, explicitly saved settings draft.</summary>
public sealed class ProfilesView : UserControl
{
    private const string NewKey = "(new)";
    private static readonly ConditionalWeakTable<WorkspaceContext, DraftStore> Stores = new();
    private readonly WorkspaceContext _context;
    private readonly DraftStore _store;
    private readonly ListBox _list = new();
    private readonly StackPanel _editor = new();
    private readonly TextBlock _status = new() { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 8, 0, 8) };
    private readonly TextBlock _listStatus = new() { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 4, 0, 8) };
    private readonly TextBlock _summary = new() { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 4, 0, 0) };
    private readonly Button _refresh = new() { Content = "Refresh", Margin = new Thickness(0, 0, 6, 0) };
    private readonly Button _new = new() { Content = "New profile" };
    private readonly List<JsonObject> _profiles = new();
    private readonly List<JsonObject> _proxies = new();
    private readonly List<JsonObject> _identities = new();
    private HashSet<string>? _running;
    private HollowApiClient? _knownApi;
    private string? _root;
    private string? _activeKey;
    private bool _busy;
    private bool _ignoreSelection;
    private bool _attached;
    private bool _hasLoadedProfiles;
    private bool _hasLoadedProxies;
    private bool _hasLoadedIdentities;
    private bool _reloadPending;
    private TextBlock? _draftState;
    private Button? _discardButton;
    private CheckBox? _proxyRequiredCheck;
    private CancellationTokenSource? _refreshCts;
    private string _notice = "";

    public ProfilesView(WorkspaceContext context)
    {
        _context = context ?? throw new ArgumentNullException(nameof(context));
        _store = Stores.GetValue(context, _ => new DraftStore());
        _knownApi = context.Api;
        _root = context.DataRoot;
        _activeKey = context.SelectedProfileId;
        AutomationProperties.SetName(this, "Workspace and profiles");
        BuildLayout();
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
        Render();
    }

    private void BuildLayout()
    {
        var outer = new DockPanel { Margin = new Thickness(20) };
        var header = new StackPanel { Margin = new Thickness(0, 0, 0, 14) };
        header.Children.Add(new TextBlock { Text = "Workspace & profiles", FontSize = 24, FontWeight = FontWeights.SemiBold });
        header.Children.Add(Help("Manage separate browser profiles. Settings are saved only when you choose Save."));
        AutomationProperties.SetName(_summary, "Workspace counts");
        header.Children.Add(_summary);
        DockPanel.SetDock(header, Dock.Top);
        outer.Children.Add(header);
        var columns = new Grid();
        columns.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(245) });
        columns.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(18) });
        columns.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        var side = new DockPanel();
        var sideTop = new StackPanel();
        sideTop.Children.Add(new TextBlock { Text = "Profiles", FontSize = 16, FontWeight = FontWeights.SemiBold });
        var actions = new WrapPanel { Margin = new Thickness(0, 8, 0, 4) };
        actions.Children.Add(_refresh);
        actions.Children.Add(_new);
        sideTop.Children.Add(actions);
        sideTop.Children.Add(_listStatus);
        DockPanel.SetDock(sideTop, Dock.Top);
        side.Children.Add(sideTop);
        AutomationProperties.SetName(_list, "Profiles list");
        _list.MinHeight = 120;
        _list.SelectionChanged += OnListSelection;
        side.Children.Add(_list);
        columns.Children.Add(side);
        var right = new DockPanel();
        AutomationProperties.SetName(_status, "Workspace status");
        DockPanel.SetDock(_status, Dock.Top);
        right.Children.Add(_status);
        var scroll = new ScrollViewer { VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled, Content = _editor };
        right.Children.Add(scroll);
        Grid.SetColumn(right, 2);
        columns.Children.Add(right);
        outer.Children.Add(columns);
        Content = outer;
        _refresh.Click += async (_, _) => await RefreshAsync();
        _new.Click += (_, _) => SelectNew();
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        if (_attached) return;
        _attached = true;
        _context.ConnectionChanged += OnConnectionChanged;
        _context.SelectionChanged += OnContextSelectionChanged;
        _store.AttachWindow(Window.GetWindow(this));
        if (!ReferenceEquals(_knownApi, _context.Api)) ResetForConnection();
        else if (_context.Api != null)
        {
            // Other screens may have changed the shared selection while this
            // view was unloaded. Existing drafts remain in the session store.
            if (_context.SelectedProfileId != _activeKey && !(_activeKey == NewKey && _context.SelectedProfileId == null))
                _activeKey = _context.SelectedProfileId;
            _ = RefreshAsync();
        }
        else Render();
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        if (!_attached) return;
        _attached = false;
        _context.ConnectionChanged -= OnConnectionChanged;
        _context.SelectionChanged -= OnContextSelectionChanged;
        if (CurrentDraft?.Dirty == true)
            _context.Report("Unsaved profile edits are kept in memory while the app stays open. Return to Profiles to save them.");
    }

    private void OnConnectionChanged(object? sender, EventArgs e) => ResetForConnection();

    private void ResetForConnection()
    {
        _knownApi = _context.Api;
        if (_context.DataRoot != null) _root = _context.DataRoot;
        _profiles.Clear();
        _proxies.Clear();
        _identities.Clear();
        _running = null;
        _hasLoadedProfiles = false;
        _hasLoadedProxies = false;
        _hasLoadedIdentities = false;
        // A disconnect must not destroy the visible draft. Reconnection selects from
        // that data root again; drafts from a different root are never reused.
        if (_context.Api != null) _activeKey = _context.SelectedProfileId;
        _notice = _context.Api == null ? "Offline. Unsaved drafts remain in memory; reconnect to save them." : "";
        Render();
        if (_context.Api != null && _attached)
        {
            if (_busy) _reloadPending = true;
            else _ = RefreshAsync();
        }
    }

    private void OnContextSelectionChanged(object? sender, EventArgs e)
    {
        if (_ignoreSelection) return;
        // Connect/Disconnect changes the API before it clears the selection.
        if (!ReferenceEquals(_knownApi, _context.Api)) return;
        string? next = _context.SelectedProfileId;
        if (next == _activeKey) return;
        if (_busy || !ConfirmSwitch())
        {
            SetContextSelection(_activeKey == NewKey ? null : _activeKey, CurrentName());
            return;
        }
        _activeKey = next;
        EnsureDraftForSelection();
        Render();
    }

    private void SetContextSelection(string? id, string? name)
    {
        _ignoreSelection = true;
        try { _context.SelectProfile(id, name); }
        finally { _ignoreSelection = false; }
    }

    private bool ConfirmSwitch()
    {
        if (CurrentDraft?.Dirty != true) return true;
        return MessageBox.Show("This profile has unsaved edits. Switch and keep the draft in memory? It is not saved until you return and choose Save.",
            "Unsaved edits", MessageBoxButton.YesNo, MessageBoxImage.Warning) == MessageBoxResult.Yes;
    }

    private void OnListSelection(object sender, SelectionChangedEventArgs e)
    {
        if (_ignoreSelection || _list.SelectedItem is not ProfileItem item || item.Id == _activeKey) return;
        if (_busy || !ConfirmSwitch()) { SyncListSelection(); return; }
        _activeKey = item.Id;
        SetContextSelection(item.Id, item.Name);
        EnsureDraftForSelection();
        Render();
    }

    private void SelectNew()
    {
        if (_busy || _context.Api == null || !ConfirmSwitch()) return;
        _activeKey = NewKey;
        SetContextSelection(null, null);
        if (_root != null && !_store.TryGet(_root, NewKey, out _)) _store.Put(_root, NewKey, Draft.New());
        Render();
    }

    private Draft? CurrentDraft => _root != null && _activeKey != null && _store.TryGet(_root, _activeKey, out var draft) ? draft : null;
    private string? CurrentName()
    {
        var name = CurrentDraft?.Text.GetValueOrDefault("name");
        if (name != null) return name;
        var profile = _profiles.FirstOrDefault(p => Str(p, "id") == _activeKey);
        return profile == null ? null : Str(profile, "name");
    }

    private void EnsureDraftForSelection()
    {
        if (_root == null || _activeKey == null || _activeKey == NewKey) return;
        var profile = _profiles.FirstOrDefault(p => Str(p, "id") == _activeKey);
        if (profile == null) return;
        if (_store.TryGet(_root, _activeKey, out var existing) && existing.Dirty) return;
        try { _store.Put(_root, _activeKey, Draft.FromProfile(profile)); }
        catch (InvalidOperationException ex) { _notice = ex.Message; }
    }

    private async Task RefreshAsync()
    {
        if (_context.Api == null) return;
        var api = _context.Api;
        _refreshCts?.Cancel();
        _refreshCts?.Dispose();
        var cts = CancellationTokenSource.CreateLinkedTokenSource(_context.SessionToken);
        _refreshCts = cts;
        var ct = cts.Token;
        SetBusy(true, "Loading workspace data…");
        var issues = new List<string>();
        try
        {
            try
            {
                var node = await api.SendAsync("GET", "/profiles", cancellationToken: ct);
                if (!ReferenceEquals(api, _context.Api) || ct.IsCancellationRequested) return;
                if (node is not JsonArray array) throw new InvalidOperationException("Invalid profile list response.");
                var list = array.OfType<JsonObject>().Where(x => !string.IsNullOrEmpty(Str(x, "id"))).Select(Clone).ToList();
                if (list.Count != array.Count) throw new InvalidOperationException("Invalid profile list response.");
                _profiles.Clear(); _profiles.AddRange(list); _hasLoadedProfiles = true;
            }
            catch (OperationCanceledException) { return; }
            catch (Exception ex) { if (!ReferenceEquals(api, _context.Api)) return; issues.Add("Profiles: " + ex.Message); }
            try
            {
                var node = await api.SendAsync("GET", "/running", cancellationToken: ct);
                if (!ReferenceEquals(api, _context.Api) || ct.IsCancellationRequested) return;
                if (node is not JsonObject map) throw new InvalidOperationException("Invalid running-state response.");
                _running = new HashSet<string>(map.Select(x => x.Key), StringComparer.Ordinal);
            }
            catch (OperationCanceledException) { return; }
            catch (Exception ex) { if (!ReferenceEquals(api, _context.Api)) return; _running = null; issues.Add("Running status: " + ex.Message); }
            try
            {
                var proxies = await LoadAttachmentsAsync(api, "/proxies", ct);
                if (!ReferenceEquals(api, _context.Api) || ct.IsCancellationRequested) return;
                _proxies.Clear(); _proxies.AddRange(proxies); _hasLoadedProxies = true;
            }
            catch (OperationCanceledException) { return; }
            catch (Exception ex) { if (!ReferenceEquals(api, _context.Api)) return; issues.Add("Proxies: " + ex.Message); }
            try
            {
                var identities = await LoadAttachmentsAsync(api, "/identities", ct);
                if (!ReferenceEquals(api, _context.Api) || ct.IsCancellationRequested) return;
                _identities.Clear(); _identities.AddRange(identities); _hasLoadedIdentities = true;
            }
            catch (OperationCanceledException) { return; }
            catch (Exception ex) { if (!ReferenceEquals(api, _context.Api)) return; issues.Add("Identities: " + ex.Message); }
            if (!ReferenceEquals(api, _context.Api) || ct.IsCancellationRequested) return;
            EnsureDraftForSelection();
            _notice = issues.Count == 0 ? "Workspace loaded." : string.Join("\n", issues) + "\nPreviously loaded data may be stale; drafts are retained.";
            Render();
        }
        finally
        {
            if (ReferenceEquals(_refreshCts, cts))
            {
                SetBusy(false);
            }
        }
    }

    private static async Task<List<JsonObject>> LoadAttachmentsAsync(HollowApiClient api, string path, CancellationToken ct)
    {
        var node = await api.SendAsync("GET", path, cancellationToken: ct);
        if (node is not JsonArray array) throw new InvalidOperationException("Invalid attachment list response.");
        var list = array.OfType<JsonObject>().Where(x => !string.IsNullOrEmpty(Str(x, "id"))).Select(Clone).ToList();
        if (list.Count != array.Count) throw new InvalidOperationException("Invalid attachment list response.");
        return list;
    }

    private void SetBusy(bool value, string? notice = null)
    {
        _busy = value;
        if (notice != null) _notice = notice;
        // Toggle enabled state and status inline without rebuilding _editor so
        // keyboard focus and scroll position are preserved across async actions.
        _refresh.IsEnabled = !_busy && _context.Api != null;
        _new.IsEnabled = !_busy && _context.Api != null && _root != null;
        _list.IsEnabled = !_busy;
        _editor.IsEnabled = !_busy;
        _status.Text = _busy ? _notice : (_context.Api == null ? "Offline. Connect to the local service to load or save profiles. " + _notice : _notice);
        if (!value && _reloadPending)
        {
            _reloadPending = false;
            if (_attached && _context.Api != null) _ = RefreshAsync();
        }
    }

    private void Render()
    {
        _refresh.IsEnabled = !_busy && _context.Api != null;
        _new.IsEnabled = !_busy && _context.Api != null && _root != null;
        _list.IsEnabled = !_busy;
        _status.Text = _busy ? _notice : (_context.Api == null ? "Offline. Connect to the local service to load or save profiles. " + _notice : _notice);
        _summary.Text = _context.Api == null ? "Workspace counts unavailable offline." :
            $"Profiles: {(_hasLoadedProfiles ? _profiles.Count.ToString(CultureInfo.InvariantCulture) : "—")}   ·   Running: {(_running == null ? "—" : _running.Count.ToString(CultureInfo.InvariantCulture))}   ·   Proxies: {(_hasLoadedProxies ? _proxies.Count.ToString(CultureInfo.InvariantCulture) : "—")}   ·   Identities: {(_hasLoadedIdentities ? _identities.Count.ToString(CultureInfo.InvariantCulture) : "—")}";
        _listStatus.Text = _busy && !_hasLoadedProfiles ? "Loading profiles…" :
            _context.Api == null ? "Profiles unavailable offline." : !_hasLoadedProfiles ? "Profiles have not loaded. Try Refresh." :
            _profiles.Count == 0 ? "No profiles yet. Create one to begin." : $"{_profiles.Count} profiles · status may be out of date";
        _ignoreSelection = true;
        try
        {
            _list.Items.Clear();
            foreach (var p in _profiles)
            {
                var id = Str(p, "id") ?? "";
                var name = Str(p, "name") ?? "Unnamed profile";
                var state = _running == null ? "Status unknown" : _running.Contains(id) ? "Running" : "Stopped";
                var dirty = _root != null && _store.TryGet(_root, id, out var d) && d.Dirty ? " · unsaved" : "";
                _list.Items.Add(new ProfileItem(id, name, $"{name}\n{state}{dirty}"));
            }
            SyncListSelectionCore();
        }
        finally { _ignoreSelection = false; }
        RenderEditor();
    }

    private void SyncListSelection()
    {
        _ignoreSelection = true;
        try { SyncListSelectionCore(); }
        finally { _ignoreSelection = false; }
    }
    private void SyncListSelectionCore() => _list.SelectedItem = _list.Items.OfType<ProfileItem>().FirstOrDefault(x => x.Id == _activeKey);

    private void RenderEditor()
    {
        _editor.Children.Clear();
        _draftState = null;
        _discardButton = null;
        _proxyRequiredCheck = null;
        var draft = CurrentDraft;
        if (draft == null)
        {
            _editor.Children.Add(Heading(_activeKey != null && _activeKey != NewKey ? "Profile unavailable" : "Select a profile"));
            _editor.Children.Add(Help(_activeKey != null && _activeKey != NewKey ? "The selected profile is not in the loaded list. Refresh or choose another profile." : "Choose a profile from the list or create a new one."));
            return;
        }
        _editor.IsEnabled = !_busy;
        _editor.Children.Add(Heading(draft.IsNew ? "New profile" : "Profile settings"));
        _draftState = Help(draft.Dirty ? "Unsaved changes · kept in memory until saved or discarded." : "No unsaved changes.");
        _editor.Children.Add(_draftState);
        var buttons = new WrapPanel { Margin = new Thickness(0, 8, 0, 12) };
        buttons.Children.Add(ActionButton(draft.IsNew ? "Create" : "Save changes", async () => { await SaveAsync(); }, _context.Api != null));
        _discardButton = ActionButton("Discard changes", () => { DiscardDraft(); return Task.CompletedTask; }, draft.Dirty);
        buttons.Children.Add(_discardButton);
        if (!draft.IsNew)
        {
            buttons.Children.Add(ActionButton("Launch", LaunchAsync, _context.Api != null));
            buttons.Children.Add(ActionButton("Stop", StopAsync, _context.Api != null));
            buttons.Children.Add(ActionButton("Audit coherence", AuditCoherenceAsync, _context.Api != null));
            buttons.Children.Add(ActionButton("1-Click Auto-fix", AutoFixCoherenceAsync, _context.Api != null));
            buttons.Children.Add(ActionButton("Purge WAF cookies", PurgeWafAsync, _context.Api != null));
            buttons.Children.Add(ActionButton("Delete", DeleteAsync, _context.Api != null));
        }
        _editor.Children.Add(buttons);
        if (_context.Api == null) _editor.Children.Add(Help("Offline draft: edits are retained in memory, but cannot be saved until connected."));
        Section("Profile & Engine");
        AddText(draft, "name", "Profile name", "Required; maximum 128 UTF-8 bytes.");
        AddEnginePicker(draft);
        AddWindowsBlueprintPicker(draft);
        AddText(draft, "color", "Profile colour", "CSS hex colour, e.g. #4f8ef7 or #abc. On a new profile, leave blank for the service-selected colour.");
        AddText(draft, "settings.homepage", "Homepage", "Blank uses Chrome's new tab. The default https://amiunique.org/ is an external site contacted on launch.");
        Section("Network & identity");
        AddAttachment(draft, "proxy_id", "Proxy", _proxies, true);
        AddAttachment(draft, "identity_id", "Geo identity", _identities, false);
        AddCheck(draft, "proxy_required", "Require a proxy (block direct launch when detached)");
        AddCheck(draft, "settings.auto_adjust_from_proxy_geo", "Match language and time zone to proxy country");
        _editor.Children.Add(Help("Selecting a proxy does not verify routing. Without one, traffic may expose your direct IP. Stop a running browser before changing its proxy route. Proxy country can change stored language/time zone on save; an attached identity takes precedence at launch."));
        AddText(draft, "settings.accept_languages", "Accept-Language", "For example en-GB,en. Blank uses browser defaults.");
        AddText(draft, "settings.timezone", "Time zone", "IANA identifier, for example Europe/London. Blank uses browser defaults.");
        Section("Browser identity & fingerprint");
        _editor.Children.Add(Help("Overrides and noise can produce a distinctive or inconsistent fingerprint; they are not a guarantee of privacy. Review settings together and verify routing separately."));
        AddText(draft, "settings.user_agent", "Custom user agent", "Blank uses the browser default; an identity can supply a platform default.");
        AddText(draft, "settings.hardware_concurrency", "Logical CPU cores", "Optional whole number, 1–128.");
        AddText(draft, "settings.device_memory", "Device memory (GB)", "Optional whole number, 1–128.");
        AddText(draft, "settings.webgl_vendor", "WebGL vendor", "Blank uses the default.");
        AddText(draft, "settings.webgl_renderer", "WebGL renderer", "Blank uses the default.");
        AddText(draft, "settings.screen_width", "Screen width (CSS pixels)", "Optional whole number, 200–16384.");
        AddText(draft, "settings.screen_height", "Screen height (CSS pixels)", "Optional whole number, 200–16384.");
        AddCheck(draft, "settings.canvas_noise", "Canvas noise");
        AddCheck(draft, "settings.audio_noise", "Audio noise");
        AddCheck(draft, "settings.client_rects_noise", "Client-rects noise");
        AddCheck(draft, "settings.media_devices_spoof", "Spoof media-device IDs");
        AddText(draft, "settings.noise_seed", "Noise seed", "Optional unsigned 64-bit integer; blank uses the service default.");
        Section("Window & engine");
        _editor.Children.Add(Help("Window geometry is constrained by the actual display. Maximum dimensions are required; minimum dimensions are optional."));
        AddText(draft, "geometry.max_width", "Maximum window width", "Whole number greater than zero.");
        AddText(draft, "geometry.max_height", "Maximum window height", "Whole number greater than zero.");
        AddText(draft, "geometry.min_width", "Minimum window width", "Optional; must not exceed maximum width.");
        AddText(draft, "geometry.min_height", "Minimum window height", "Optional; must not exceed maximum height.");
        AddCheck(draft, "settings.headless", "Run headless");
        AddCheck(draft, "settings.hide_automation", "Hide automation signals");
        AddText(draft, "settings.extra_args", "Extra browser arguments", "One per line. Some flags are blocked to protect isolation; unsafe flags can change routing or security.", true);
        AddText(draft, "settings.extensions", "Unpacked extension directories", "One path per line. Chrome executes extensions as code; add only directories you trust.", true);
        _editor.Children.Add(Help("Changes to a running browser may require a restart. Fingerprint inspection, archive and cookie operations are available on their respective screens, not here."));
    }

    private static TextBlock Heading(string text) => new() { Text = text, FontSize = 19, FontWeight = FontWeights.SemiBold, Margin = new Thickness(0, 0, 0, 6) };
    private static TextBlock Help(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap, Opacity = 0.8, Margin = new Thickness(0, 3, 0, 7) };
    private void Section(string title) => _editor.Children.Add(new TextBlock { Text = title, FontSize = 16, FontWeight = FontWeights.SemiBold, Margin = new Thickness(0, 16, 0, 5) });
    private static Button ActionButton(string title, Func<Task> action, bool enabled)
    {
        var button = new Button { Content = title, IsEnabled = enabled, Margin = new Thickness(0, 0, 6, 6), Padding = new Thickness(10, 5, 10, 5) };
        AutomationProperties.SetName(button, title);
        button.Click += async (_, _) => await action();
        return button;
    }

    private void AddText(Draft draft, string key, string title, string hint, bool multiline = false)
    {
        var box = new TextBox { Text = draft.Text.GetValueOrDefault(key) ?? "", MinWidth = 180, MaxWidth = 700, HorizontalAlignment = HorizontalAlignment.Stretch,
            AcceptsReturn = multiline, TextWrapping = multiline ? TextWrapping.Wrap : TextWrapping.NoWrap, MinHeight = multiline ? 62 : 26,
            VerticalScrollBarVisibility = multiline ? ScrollBarVisibility.Auto : ScrollBarVisibility.Hidden };
        AutomationProperties.SetName(box, title);
        AutomationProperties.SetHelpText(box, hint);
        var label = new Label { Content = title, Target = box, Padding = new Thickness(0), Margin = new Thickness(0, 7, 0, 3) };
        _editor.Children.Add(label);
        _editor.Children.Add(box);
        _editor.Children.Add(Help(hint));
        box.TextChanged += (_, _) => { draft.Text[key] = box.Text; MarkChanged(draft, key); };
    }

    private void AddCheck(Draft draft, string key, string title)
    {
        var check = new CheckBox { Content = title, IsChecked = draft.Flags.GetValueOrDefault(key), Margin = new Thickness(0, 7, 0, 3) };
        AutomationProperties.SetName(check, title);
        check.Checked += (_, _) => { draft.Flags[key] = true; MarkChanged(draft, key); };
        check.Unchecked += (_, _) => { draft.Flags[key] = false; MarkChanged(draft, key); };
        if (key == "proxy_required") _proxyRequiredCheck = check;
        _editor.Children.Add(check);
    }

    private void AddAttachment(Draft draft, string key, string title, List<JsonObject> values, bool proxy)
    {
        var combo = new ComboBox { MinWidth = 180, MaxWidth = 700, HorizontalAlignment = HorizontalAlignment.Stretch };
        AutomationProperties.SetName(combo, title);
        combo.Items.Add(new AttachmentItem(null, proxy ? "None — direct connection unless blocked" : "None"));
        var current = draft.Text.GetValueOrDefault(key);
        if (!string.IsNullOrEmpty(current) && values.All(v => Str(v, "id") != current))
            combo.Items.Add(new AttachmentItem(current, "Unavailable attachment (" + current + ")"));
        foreach (var item in values)
        {
            string id = Str(item, "id") ?? "";
            string label = proxy ? (Str(item, "name") ?? id) : (Str(item, "timezone") ?? "Unknown zone") + " · " + (Str(item, "language") ?? "Unknown language");
            combo.Items.Add(new AttachmentItem(id, label));
        }
        combo.SelectedItem = combo.Items.OfType<AttachmentItem>().FirstOrDefault(x => x.Id == (string.IsNullOrEmpty(current) ? null : current));
        _editor.Children.Add(new Label { Content = title, Target = combo, Padding = new Thickness(0), Margin = new Thickness(0, 7, 0, 3) });
        _editor.Children.Add(combo);
        combo.SelectionChanged += (_, _) =>
        {
            if (combo.SelectedItem is not AttachmentItem selected) return;
            draft.Text[key] = selected.Id ?? "";
            MarkChanged(draft, key);
            // Attaching a proxy opts into protection from subsequent direct launches
            // without destroying the visual tree or closing the ComboBox.
            if (proxy && selected.Id != null && !draft.Flags.GetValueOrDefault("proxy_required"))
            {
                draft.Flags["proxy_required"] = true;
                draft.Changed.Add("proxy_required");
                if (_proxyRequiredCheck != null) _proxyRequiredCheck.IsChecked = true;
            }
        };
    }

    private void MarkChanged(Draft draft, string key)
    {
        draft.Changed.Add(key);
        if (_draftState != null) _draftState.Text = "Unsaved changes · kept in memory until saved or discarded.";
        if (_discardButton != null) _discardButton.IsEnabled = true;
        _status.Text = "Unsaved changes. Save explicitly; drafts are retained on errors and while switching profiles.";
    }

    private async Task<bool> SaveAsync()
    {
        var draft = CurrentDraft;
        var api = _context.Api;
        var root = _root;
        var key = _activeKey;
        if (draft == null || api == null || root == null || key == null || _busy) return false;
        JsonObject body;
        try { body = BuildRequest(draft); }
        catch (Exception ex) { _notice = "Please correct the draft: " + ex.Message; Render(); return false; }
        SetBusy(true, draft.IsNew ? "Creating profile…" : "Saving profile…");
        bool submitted = false;
        try
        {
            if (!draft.IsNew)
            {
                var latest = await api.SendAsync("GET", ProfilePath(key));
                if (!ReferenceEquals(api, _context.Api)) return false;
                if (latest is not JsonObject server || Str(server, "updated_at") == null || Str(draft.Baseline!, "updated_at") == null)
                    throw new InvalidOperationException("Could not verify the profile version. Refresh before saving.");
                if (Str(server, "updated_at") != Str(draft.Baseline!, "updated_at"))
                    throw new InvalidOperationException("This profile changed on the server since the draft was loaded. Your edits are retained. Refresh the workspace before discarding and reloading the newer version.");
            }
            submitted = true;
            var response = await api.SendAsync(draft.IsNew ? "POST" : "PATCH", draft.IsNew ? "/profiles" : ProfilePath(key), body);
            if (!ReferenceEquals(api, _context.Api)) return false;
            if (response is not JsonObject saved || string.IsNullOrEmpty(Str(saved, "id")))
                throw new InvalidOperationException("The service returned an incomplete success response. Refresh before retrying; the request may have succeeded.");
            var savedDraft = Draft.FromProfile(saved);
            string id = Str(saved, "id")!;
            _store.Remove(root, key);
            _store.Put(root, id, savedDraft);
            int index = _profiles.FindIndex(x => Str(x, "id") == id);
            if (index < 0) _profiles.Add(Clone(saved)); else _profiles[index] = Clone(saved);
            // A different screen can change the shared selection while this
            // view is unloaded and the request is still in flight.
            bool stillSelected = _activeKey == key && (key == NewKey ? _context.SelectedProfileId == null : _context.SelectedProfileId == key);
            if (stillSelected)
            {
                _activeKey = id;
                SetContextSelection(id, Str(saved, "name"));
            }
            _notice = "Profile saved.";
            _context.Report("Profile saved.");
            Render();
            return true;
        }
        catch (Exception ex)
        {
            if (ReferenceEquals(api, _context.Api))
            {
                _notice = "Could not save: " + ex.Message + " Your draft is retained." + (submitted ? " If the connection failed, refresh before retrying because the server may have applied the request." : "");
                _context.Report(_notice, true);
            }
            return false;
        }
        finally { SetBusy(false); }
    }

    private static JsonObject BuildRequest(Draft draft)
    {
        // Name is mandatory on PATCH, so preserve its original whitespace when
        // editing another field rather than silently normalizing it.
        string name = draft.Text.GetValueOrDefault("name") ?? "";
        if (string.IsNullOrWhiteSpace(name) || Encoding.UTF8.GetByteCount(name) > 128) throw new InvalidOperationException("Profile name is required and must be at most 128 UTF-8 bytes.");
        var body = new JsonObject { ["name"] = name };
        if (draft.Changed.Contains("color"))
        {
            string color = (draft.Text.GetValueOrDefault("color") ?? "").Trim();
            if (!(draft.IsNew && color.Length == 0))
            {
                if ((color.Length != 4 && color.Length != 7) || color[0] != '#' || !color.Skip(1).All(Uri.IsHexDigit))
                    throw new InvalidOperationException("Colour must be #RGB or #RRGGBB.");
                body["color"] = color;
            }
        }
        foreach (string key in new[] { "proxy_id", "identity_id" })
            if (draft.Changed.Contains(key)) body[key] = OptionalText(draft.Text.GetValueOrDefault(key));
        if (draft.Changed.Contains("engine"))
        {
            var eng = (draft.Text.GetValueOrDefault("engine") ?? "vendored").Trim();
            if (eng is "vendored" or "hollow") body["engine"] = eng;
        }
        if (draft.Changed.Contains("proxy_required")) body["proxy_required"] = draft.Flags.GetValueOrDefault("proxy_required");
        if (draft.Changed.Any(x => x.StartsWith("geometry.", StringComparison.Ordinal)))
        {
            var geo = Clone(draft.Geometry);
            uint maxW = RequiredUint(draft.Text.GetValueOrDefault("geometry.max_width"), "Maximum window width");
            uint maxH = RequiredUint(draft.Text.GetValueOrDefault("geometry.max_height"), "Maximum window height");
            uint? minW = OptionalUint(draft.Text.GetValueOrDefault("geometry.min_width"), "Minimum window width", 1, uint.MaxValue);
            uint? minH = OptionalUint(draft.Text.GetValueOrDefault("geometry.min_height"), "Minimum window height", 1, uint.MaxValue);
            if (minW > maxW || minH > maxH) throw new InvalidOperationException("Minimum window dimensions cannot exceed their maximums.");
            geo["max_width"] = maxW; geo["max_height"] = maxH;
            geo["min_width"] = minW.HasValue ? JsonValue.Create(minW.Value) : null;
            geo["min_height"] = minH.HasValue ? JsonValue.Create(minH.Value) : null;
            body["geometry"] = geo;
        }
        if (draft.Changed.Any(x => x.StartsWith("settings.", StringComparison.Ordinal)))
        {
            // Settings is an atomic replacement. Start from the complete server
            // object, including unrecognised fields, and change only edited keys.
            var settings = Clone(draft.Settings);
            foreach (string key in draft.Changed.Where(x => x.StartsWith("settings.", StringComparison.Ordinal)))
            {
                string field = key.Substring("settings.".Length);
                if (draft.Flags.ContainsKey(key)) settings[field] = draft.Flags[key];
                else if (field is "hardware_concurrency" or "device_memory" or "screen_width" or "screen_height")
                {
                    uint min = field.StartsWith("screen_", StringComparison.Ordinal) ? 200U : 1U;
                    uint max = min == 200 ? 16384U : 128U;
                    uint? value = OptionalUint(draft.Text.GetValueOrDefault(key), field.Replace('_', ' '), min, max);
                    settings[field] = value.HasValue ? JsonValue.Create(value.Value) : null;
                }
                else if (field == "noise_seed")
                {
                    string seed = (draft.Text.GetValueOrDefault(key) ?? "").Trim();
                    if (seed.Length == 0) settings[field] = null;
                    else if (ulong.TryParse(seed, NumberStyles.None, CultureInfo.InvariantCulture, out ulong number)) settings[field] = JsonValue.Create(number);
                    else throw new InvalidOperationException("Noise seed must be an unsigned 64-bit integer or blank.");
                }
                else if (field is "extra_args" or "extensions")
                {
                    var lines = (draft.Text.GetValueOrDefault(key) ?? "").Replace("\r\n", "\n").Split('\n').Select(x => x.Trim()).Where(x => x.Length > 0);
                    var arr = new JsonArray(); foreach (string line in lines) arr.Add(line);
                    settings[field] = arr;
                }
                else settings[field] = OptionalText(draft.Text.GetValueOrDefault(key));
            }
            body["settings"] = settings;
        }
        return body;
    }

    private static string? OptionalText(string? text) => string.IsNullOrWhiteSpace(text) ? null : text;
    private static uint RequiredUint(string? text, string label) => OptionalUint(text, label, 1, uint.MaxValue) ?? throw new InvalidOperationException(label + " is required.");
    private static uint? OptionalUint(string? text, string label, uint min, uint max)
    {
        text = (text ?? "").Trim();
        if (text.Length == 0) return null;
        if (!uint.TryParse(text, NumberStyles.None, CultureInfo.InvariantCulture, out uint number) || number < min || number > max)
            throw new InvalidOperationException($"{label} must be a whole number from {min} to {max}, or blank when optional.");
        return number;
    }

    private async Task LaunchAsync()
    {
        var draft = CurrentDraft;
        if (draft == null || draft.IsNew || _context.Api == null || _busy) return;
        if (draft.Dirty)
        {
            if (!await SaveAsync()) return;
            draft = CurrentDraft;
            if (draft == null) return;
        }
        var api = _context.Api;
        var key = _activeKey;
        var root = _root;
        if (api == null || key == null || root == null) return;
        bool direct = string.IsNullOrEmpty(draft.Text.GetValueOrDefault("proxy_id"));
        bool blocked = direct && draft.Flags.GetValueOrDefault("proxy_required");
        if (blocked)
        {
            _notice = "Launch blocked: this profile requires a proxy before launching. Attach a proxy or uncheck Require a proxy.";
            _status.Text = _notice;
            _context.Report(_notice, true);
            return;
        }
        var note = direct ? "Launching browser (direct connection)…" : "Launching browser via configured proxy…";
        await ProfileActionAsync("POST", "/launch", new JsonObject { ["themed"] = false }, note, "Browser launched.");
    }

    private async Task StopAsync()
    {
        if (CurrentDraft == null || _context.Api == null || _busy) return;
        await ProfileActionAsync("POST", "/stop", null, "Stopping browser…", "Browser stopped.");
    }

    private async Task ProfileActionAsync(string method, string suffix, JsonObject? body, string busyMessage, string success)
    {
        var api = _context.Api; var key = _activeKey;
        if (api == null || key == null || key == NewKey || _busy) return;
        SetBusy(true, busyMessage);
        bool accepted = false;
        try
        {
            await api.SendAsync(method, ProfilePath(key) + suffix, body);
            accepted = true;
            var node = await api.SendAsync("GET", "/running");
            if (!ReferenceEquals(api, _context.Api)) return;
            if (node is not JsonObject map) throw new InvalidOperationException("Invalid running-state response.");
            _running = new HashSet<string>(map.Select(x => x.Key), StringComparer.Ordinal);
            bool expected = suffix == "/launch" ? _running.Contains(key) : !_running.Contains(key);
            _notice = expected ? success : "Request accepted, but running state did not reflect the change yet. Refresh to recheck.";
            _context.Report(_notice, !expected);
            Render();
        }
        catch (Exception ex) { if (ReferenceEquals(api, _context.Api)) { _running = null; _notice = (accepted ? "Request accepted, but state could not be verified: " : "Action failed: ") + ex.Message; _context.Report(_notice, true); } }
        finally { SetBusy(false); }
    }

    private async Task DeleteAsync()
    {
        var draft = CurrentDraft; var api = _context.Api; var root = _root; var key = _activeKey;
        if (draft == null || draft.IsNew || api == null || root == null || key == null || _busy) return;
        string extra = draft.Dirty ? " This also discards your unsaved settings draft." : "";
        if (MessageBox.Show("Permanently delete this profile and its browser data? The service stops its browser first." + extra, "Delete profile", MessageBoxButton.YesNo, MessageBoxImage.Warning) != MessageBoxResult.Yes) return;
        SetBusy(true, "Deleting profile…");
        try
        {
            await api.SendAsync("DELETE", ProfilePath(key));
            if (!ReferenceEquals(api, _context.Api)) return;
            _profiles.RemoveAll(p => Str(p, "id") == key); _running?.Remove(key); _store.Remove(root, key);
            if (_context.SelectedProfileId == key) SetContextSelection(null, null);
            if (_activeKey == key) _activeKey = _context.SelectedProfileId;
            _notice = "Profile deleted."; _context.Report(_notice);
            Render();
        }
        catch (Exception ex) { if (ReferenceEquals(api, _context.Api)) { _notice = "Delete failed: " + ex.Message + " The draft is retained. If the connection failed, refresh before retrying."; _context.Report(_notice, true); } }
        finally { SetBusy(false); }
    }

    private void DiscardDraft()
    {
        var draft = CurrentDraft;
        if (draft == null || !draft.Dirty || _root == null || _activeKey == null) return;
        if (MessageBox.Show("Discard the unsaved edits in this draft?", "Discard changes", MessageBoxButton.YesNo, MessageBoxImage.Warning) != MessageBoxResult.Yes) return;
        string key = _activeKey;
        _store.Remove(_root, key);
        if (key == NewKey) _store.Put(_root, key, Draft.New());
        else EnsureDraftForSelection();
        _notice = "Unsaved changes discarded.";
        Render();
    }

    private void AddEnginePicker(Draft draft)
    {
        var combo = new ComboBox { MinWidth = 220, MaxWidth = 700, HorizontalAlignment = HorizontalAlignment.Stretch };
        AutomationProperties.SetName(combo, "Browser engine");
        var vendored = new ComboBoxItem { Content = "Standard (Chromium 146)", Tag = "vendored" };
        var hollow = new ComboBoxItem { Content = "Hollow Engine (Native Anti-Detect Fork)", Tag = "hollow" };
        combo.Items.Add(vendored);
        combo.Items.Add(hollow);
        var current = draft.Text.GetValueOrDefault("engine") ?? "vendored";
        combo.SelectedItem = current == "hollow" ? hollow : vendored;
        _editor.Children.Add(new Label { Content = "Browser engine", Target = combo, Padding = new Thickness(0), Margin = new Thickness(0, 7, 0, 3) });
        _editor.Children.Add(combo);
        _editor.Children.Add(Help("Use Standard Chromium by default, or opt into Hollow Engine for native C++ fingerprint & TLS JA4 coherence."));
        combo.SelectionChanged += (_, _) =>
        {
            if (combo.SelectedItem is ComboBoxItem { Tag: string tag })
            {
                draft.Text["engine"] = tag;
                MarkChanged(draft, "engine");
            }
        };
    }

    private void AddWindowsBlueprintPicker(Draft draft)
    {
        var row = new WrapPanel { Margin = new Thickness(0, 6, 0, 6) };
        var picker = new ComboBox { MinWidth = 340, MaxWidth = 560, Margin = new Thickness(0, 0, 8, 4) };
        AutomationProperties.SetName(picker, "Windows Chrome 146 hardware blueprint");
        foreach (var bp in HollowCatalog.WindowsBlueprints) picker.Items.Add(bp);
        picker.SelectedIndex = 0;
        var apply = new Button { Content = "Apply Win11 Blueprint", Padding = new Thickness(10, 5, 10, 5), Margin = new Thickness(0, 0, 0, 4) };
        apply.Click += (_, _) =>
        {
            if (picker.SelectedItem is not WindowsHardwareBlueprint bp) return;
            draft.Text["settings.user_agent"] = bp.UserAgent;
            draft.Text["settings.webgl_vendor"] = bp.WebGlVendor;
            draft.Text["settings.webgl_renderer"] = bp.WebGlRenderer;
            draft.Text["settings.hardware_concurrency"] = bp.Cores.ToString(CultureInfo.InvariantCulture);
            draft.Text["settings.device_memory"] = bp.MemoryGb.ToString(CultureInfo.InvariantCulture);
            draft.Text["settings.screen_width"] = bp.ScreenWidth.ToString(CultureInfo.InvariantCulture);
            draft.Text["settings.screen_height"] = bp.ScreenHeight.ToString(CultureInfo.InvariantCulture);
            draft.Flags["settings.hide_automation"] = true;
            draft.Flags["settings.canvas_noise"] = true;
            draft.Flags["settings.audio_noise"] = true;
            foreach (var k in new[] { "settings.user_agent", "settings.webgl_vendor", "settings.webgl_renderer", "settings.hardware_concurrency", "settings.device_memory", "settings.screen_width", "settings.screen_height", "settings.hide_automation", "settings.canvas_noise", "settings.audio_noise" })
                draft.Changed.Add(k);
            _notice = $"Applied blueprint: {bp.Label}. Click Save to persist.";
            _context.Report(_notice);
            Render();
        };
        row.Children.Add(picker);
        row.Children.Add(apply);
        _editor.Children.Add(new Label { Content = "Hardware Blueprint Preset (Chrome 146)", Padding = new Thickness(0), Margin = new Thickness(0, 7, 0, 3) });
        _editor.Children.Add(row);
    }

    private async Task AuditCoherenceAsync()
    {
        var api = _context.Api;
        var key = _activeKey;
        if (api == null || string.IsNullOrEmpty(key) || key == NewKey || _busy) return;
        SetBusy(true, "Running 4-pillar, 10-gate coherence audit…");
        try
        {
            var report = await api.GetCoherenceAsync(key);
            if (!ReferenceEquals(api, _context.Api)) return;
            var fixNote = report.AutoFixableCount > 0 ? $" · {report.AutoFixableCount} auto-fixable" : "";
            _notice = $"Coherence {report.Band.ToUpperInvariant()} · {report.Score:0}/100 (IP {report.IpNetwork:0} · Wire {report.TransportWire:0} · HW {report.BrowserHardware:0} · Storage {report.StorageMaturity:0}){fixNote}. {report.ShortReport}";
            _context.Report(_notice, report.Band == "veto");
            Render();
        }
        catch (Exception ex)
        {
            _notice = "Coherence audit failed: " + ex.Message;
            _context.Report(_notice, true);
            Render();
        }
        finally { SetBusy(false); }
    }

    private async Task AutoFixCoherenceAsync()
    {
        var api = _context.Api;
        var key = _activeKey;
        if (api == null || string.IsNullOrEmpty(key) || key == NewKey || _busy) return;
        SetBusy(true, "Applying 1-click coherence auto-fix…");
        try
        {
            var fix = await api.AutoFixCoherenceAsync(key);
            if (!ReferenceEquals(api, _context.Api)) return;
            var details = fix.AppliedFixes.Count > 0 ? " (" + string.Join("; ", fix.AppliedFixes) + ")" : "";
            _notice = $"Auto-fixed coherence: {fix.BeforeScore:0} → {fix.AfterScore:0}/100 ({fix.Report.Band.ToUpperInvariant()}), purged {fix.PurgedWafTokens} WAF cookies{details}.";
            _context.Report(_notice);
            await RefreshAsync();
        }
        catch (Exception ex)
        {
            _notice = "Auto-fix failed: " + ex.Message;
            _context.Report(_notice, true);
            Render();
        }
        finally { SetBusy(false); }
    }

    private async Task PurgeWafAsync()
    {
        var api = _context.Api;
        var key = _activeKey;
        if (api == null || string.IsNullOrEmpty(key) || key == NewKey || _busy) return;
        SetBusy(true, "Purging stale WAF clearance cookies…");
        try
        {
            var node = await api.PurgeWafCookiesAsync(key);
            var purgedCount = (node?["purged"] as JsonArray)?.Count ?? 0;
            _notice = $"Purged {purgedCount} stale WAF clearance cookie(s) while preserving login sessions.";
            _context.Report(_notice);
            Render();
        }
        catch (Exception ex)
        {
            _notice = "WAF purge failed: " + ex.Message;
            _context.Report(_notice, true);
            Render();
        }
        finally { SetBusy(false); }
    }

    private static string ProfilePath(string id) => "/profiles/" + Uri.EscapeDataString(id);
    private static JsonObject Clone(JsonObject value) => (JsonObject)value.DeepClone();
    private static string? Str(JsonObject obj, string key)
    {
        try { return obj[key]?.GetValue<string>(); } catch (InvalidOperationException) { return null; }
    }
    private static string Scalar(JsonObject obj, string key)
    {
        var value = obj[key];
        if (value == null) return "";
        if (value is JsonArray arr) return string.Join("\n", arr.Select(x => x?.GetValue<string>() ?? ""));
        if (value is JsonValue scalar && scalar.TryGetValue<string>(out var s)) return s;
        return value.ToJsonString();
    }
    private static bool Bool(JsonObject obj, string key)
    {
        try { return obj[key]?.GetValue<bool>() ?? false; } catch (InvalidOperationException) { return false; }
    }

    private sealed record ProfileItem(string Id, string Name, string Label) { public override string ToString() => Label; }
    private sealed record AttachmentItem(string? Id, string Label) { public override string ToString() => Label; }

    private sealed class Draft
    {
        public JsonObject? Baseline { get; private init; }
        public JsonObject Settings { get; private init; } = new();
        public JsonObject Geometry { get; private init; } = new();
        public Dictionary<string, string> Text { get; } = new(StringComparer.Ordinal);
        public Dictionary<string, bool> Flags { get; } = new(StringComparer.Ordinal);
        public HashSet<string> Changed { get; } = new(StringComparer.Ordinal);
        public bool IsNew => Baseline == null;
        public bool Dirty => Changed.Count != 0;

        public static Draft New()
        {
            // These are the Rust BrowserSettings/WindowGeometry defaults. If no
            // settings were edited they are omitted and the service chooses them.
            var settings = JsonNode.Parse("{\"headless\":false,\"user_agent\":null,\"accept_languages\":null,\"timezone\":null,\"homepage\":\"https://amiunique.org/\",\"auto_adjust_from_proxy_geo\":false,\"hide_automation\":false,\"hardware_concurrency\":null,\"device_memory\":null,\"webgl_vendor\":null,\"webgl_renderer\":null,\"canvas_noise\":false,\"audio_noise\":false,\"client_rects_noise\":false,\"media_devices_spoof\":false,\"noise_seed\":null,\"screen_width\":null,\"screen_height\":null,\"extra_args\":[],\"extensions\":[]}")!.AsObject();
            var geometry = JsonNode.Parse("{\"max_width\":1512,\"max_height\":982,\"min_width\":null,\"min_height\":null}")!.AsObject();
            var draft = new Draft { Settings = settings, Geometry = geometry };
            draft.Fill(new JsonObject { ["name"] = "", ["color"] = "", ["proxy_required"] = false });
            return draft;
        }

        public static Draft FromProfile(JsonObject profile)
        {
            if (profile["settings"] is not JsonObject settings || profile["geometry"] is not JsonObject geometry || Str(profile, "id") == null || Str(profile, "name") == null)
                throw new InvalidOperationException("Profile response lacks complete settings or geometry; editing is disabled to avoid losing data.");
            var draft = new Draft { Baseline = Clone(profile), Settings = Clone(settings), Geometry = Clone(geometry) };
            draft.Fill(profile);
            return draft;
        }
        private void Fill(JsonObject profile)
        {
            foreach (var key in new[] { "name", "color", "proxy_id", "identity_id", "engine" }) Text[key] = Scalar(profile, key);
            if (string.IsNullOrWhiteSpace(Text.GetValueOrDefault("engine"))) Text["engine"] = "vendored";
            Flags["proxy_required"] = Bool(profile, "proxy_required");
            foreach (var key in new[] { "user_agent", "accept_languages", "timezone", "homepage", "hardware_concurrency", "device_memory", "webgl_vendor", "webgl_renderer", "noise_seed", "screen_width", "screen_height", "extra_args", "extensions" }) Text["settings." + key] = Scalar(Settings, key);
            foreach (var key in new[] { "headless", "auto_adjust_from_proxy_geo", "hide_automation", "canvas_noise", "audio_noise", "client_rects_noise", "media_devices_spoof" }) Flags["settings." + key] = Bool(Settings, key);
            foreach (var key in new[] { "max_width", "max_height", "min_width", "min_height" }) Text["geometry." + key] = Scalar(Geometry, key);
        }
    }

    private sealed class DraftStore
    {
        private readonly Dictionary<string, Dictionary<string, Draft>> _roots = new(StringComparer.OrdinalIgnoreCase);
        private Window? _window;
        public bool TryGet(string root, string key, out Draft draft)
        {
            if (_roots.TryGetValue(root, out var drafts) && drafts.TryGetValue(key, out var found)) { draft = found; return true; }
            draft = null!; return false;
        }
        public void Put(string root, string key, Draft draft)
        {
            if (!_roots.TryGetValue(root, out var drafts)) _roots[root] = drafts = new Dictionary<string, Draft>(StringComparer.Ordinal);
            drafts[key] = draft;
        }
        public void Remove(string root, string key) { if (_roots.TryGetValue(root, out var drafts)) drafts.Remove(key); }
        public void AttachWindow(Window? window)
        {
            if (ReferenceEquals(_window, window)) return;
            if (_window != null) _window.Closing -= OnClosing;
            _window = window;
            if (_window != null) _window.Closing += OnClosing;
        }
        private void OnClosing(object? sender, CancelEventArgs e)
        {
            if (!_roots.Values.SelectMany(x => x.Values).Any(x => x.Dirty)) return;
            if (MessageBox.Show("There are unsaved profile drafts. Closing the app will permanently discard them. Close anyway?", "Unsaved profile edits", MessageBoxButton.YesNo, MessageBoxImage.Warning) != MessageBoxResult.Yes) e.Cancel = true;
        }
    }
}
