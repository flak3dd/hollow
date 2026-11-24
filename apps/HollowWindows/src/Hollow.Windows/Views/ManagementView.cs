using System.IO;
using System.Text.Json.Nodes;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using Hollow.Core;
using Microsoft.Win32;

namespace Hollow.Windows.Views;

/// <summary>Archive transfers, server-backed panel appearance, and local help.</summary>
public sealed class ManagementView : UserControl
{
    private readonly WorkspaceContext _context;
    private HollowApiClient? _observedApi;
    private int _connectionVersion;
    private bool _busy;
    private bool _subscribed;

    private readonly TextBlock _connection = Status();
    private readonly TextBlock _dataRoot = Status();
    private readonly TextBlock _serverStatus = Status();
    private readonly TextBlock _archiveStatus = Status();
    private readonly TextBlock _inspection = Status();
    private readonly TextBlock _exportStatus = Status();
    private readonly TextBlock _appearanceStatus = Status();
    private readonly TextBox _archivePath = new() { MinWidth = 240, Margin = new Thickness(0, 3, 0, 8) };
    private readonly ComboBox _profiles = new() { MinWidth = 220, Margin = new Thickness(0, 3, 0, 8) };
    private readonly ComboBox _theme = Picker("Theme", "light", "dark", "auto");
    private readonly ComboBox _accent = Picker("Accent", SkinAccents.Label, SkinAccents.Values.ToArray());
    private readonly ComboBox _radius = Picker("Corners", "sharp", "rounded", "pill");
    private readonly ComboBox _density = Picker("Density", "compact", "comfortable");
    private readonly Button _browse = Button("Choose archive…", "Choose an archive file");
    private readonly Button _inspect = Button("Inspect archive", "Inspect the chosen archive");
    private readonly Button _import = Button("Import archive…", "Import the chosen archive as a new profile");
    private readonly Button _loadProfiles = Button("Load profiles", "Load profiles and running status for export");
    private readonly Button _export = Button("Export profile", "Export the selected stopped profile");
    private readonly Button _loadAppearance = Button("Load appearance", "Load current server appearance");
    private readonly Button _applyAppearance = Button("Apply skin", "Apply the appearance draft to the server");
    private readonly Button _revertAppearance = Button("Revert draft…", "Discard the appearance draft");
    private readonly Button _checkServer = Button("Check connection", "Check local service health");

    private bool _profilesReady;
    private bool _changingProfile;
    private bool _profileChosenByUser;
    private bool _changingSkin;
    private bool _skinReady;
    private bool _skinDirty;
    private Skin? _serverSkin;
    private readonly List<ProfileOption> _profileOptions = new();
    private HashSet<string> _running = new(StringComparer.Ordinal);

    public ManagementView(WorkspaceContext context)
    {
        _context = context ?? throw new ArgumentNullException(nameof(context));
        _observedApi = context.Api;
        AutomationProperties.SetName(_archivePath, "Archive file path");
        AutomationProperties.SetName(_profiles, "Profile to export");
        _archivePath.TextChanged += (_, _) =>
        {
            _inspection.Text = "No archive inspected. Inspection shows metadata only, not proof of origin or safety.";
            UpdateEnabled();
        };
        _profiles.SelectionChanged += (_, _) =>
        {
            if (!_changingProfile) _profileChosenByUser = true;
            UpdateEnabled();
        };
        foreach (var picker in new[] { _theme, _accent, _radius, _density })
            picker.SelectionChanged += (_, _) => SkinChanged();

        _browse.Click += (_, _) => ChooseArchive();
        _inspect.Click += async (_, _) => await InspectAsync();
        _import.Click += async (_, _) => await ImportAsync();
        _loadProfiles.Click += async (_, _) => await LoadProfilesAsync();
        _export.Click += async (_, _) => await ExportAsync();
        _loadAppearance.Click += async (_, _) => await LoadSkinAsync();
        _applyAppearance.Click += async (_, _) => await ApplySkinAsync();
        _revertAppearance.Click += (_, _) => RevertSkin();
        _checkServer.Click += async (_, _) => await CheckServerAsync();

        var tabs = new TabControl();
        tabs.Items.Add(new TabItem { Header = "Archives", Content = Scroll(ArchivesContent()) });
        tabs.Items.Add(new TabItem { Header = "Appearance", Content = Scroll(AppearanceContent()) });
        tabs.Items.Add(new TabItem { Header = "Server & help", Content = Scroll(HelpContent()) });
        var root = new DockPanel { Margin = new Thickness(18) };
        var heading = new StackPanel();
        heading.Children.Add(new TextBlock { Text = "Management", FontSize = 24, FontWeight = FontWeights.SemiBold, Margin = new Thickness(0, 0, 0, 5) });
        heading.Children.Add(_connection);
        heading.Children.Add(_dataRoot);
        DockPanel.SetDock(heading, Dock.Top);
        root.Children.Add(heading);
        root.Children.Add(tabs);
        Content = root;

        _archiveStatus.Text = "Choose a local archive to inspect or import.";
        _inspection.Text = "No archive inspected. Inspection shows metadata only, not proof of origin or safety.";
        _exportStatus.Text = "Load profiles to choose a stopped profile. No exports in this view yet.";
        _appearanceStatus.Text = "Load appearance to see the current server settings.";
        _serverStatus.Text = "Connection has not been checked in this view.";
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
        UpdateConnectionText();
        UpdateEnabled();
    }

    private UIElement ArchivesContent()
    {
        var panel = ContentPanel();
        panel.Children.Add(Paragraph("Transfer profile data", 20, true));
        panel.Children.Add(Paragraph("Inspect, import, or export stopped profile archives. Archive paths are validated against path traversal, alternate data streams, and reserved Windows device names."));
        panel.Children.Add(Section("Trust before importing", Stack(
            Paragraph("Archives are unsigned. Import only files you trust; inspection checks metadata and manifest structure without proving origin."),
            Paragraph("Archives may contain sensitive profile data. Keep exports private."))));

        var pathLabel = new Label { Content = "Archive path", Target = _archivePath };
        var importPanel = Stack(pathLabel, _archivePath, Buttons(_browse, _inspect, _import), _archiveStatus, _inspection);
        panel.Children.Add(Section("Inspect or import", importPanel));

        var profileLabel = new Label { Content = "Profile to export", Target = _profiles };
        var exportPanel = Stack(
            Paragraph("The service writes a new ZIP under its data root, in archives/. The destination cannot be chosen here. Stop the profile before exporting."),
            _loadProfiles, profileLabel, _profiles, _export, _exportStatus);
        panel.Children.Add(Section("Export profile", exportPanel));
        return panel;
    }

    private UIElement AppearanceContent()
    {
        var panel = ContentPanel();
        panel.Children.Add(Paragraph("Appearance", 20, true));
        panel.Children.Add(Paragraph("This global skin affects the local web panel and themed browser launches."));
        panel.Children.Add(Section("Panel skin", Stack(
            Field("Theme", _theme), Field("Accent", _accent), Field("Corners", _radius), Field("Density", _density),
            _appearanceStatus, Buttons(_loadAppearance, _applyAppearance, _revertAppearance))));
        panel.Children.Add(Section("How it applies", Stack(
            Paragraph("Theme and accent apply to themed browser launches; corners and density affect the web panel."),
            Paragraph("Themed launch requires a vendored Chromium engine pinned under the data root."))));
        return panel;
    }

    private UIElement HelpContent()
    {
        var panel = ContentPanel();
        panel.Children.Add(Paragraph("Server & help", 20, true));
        panel.Children.Add(Section("Local service", Stack(
            Paragraph("Connect to a local Hollow service using the application's connection controls. A configured connection is not proof that the service is responding."),
            _checkServer, _serverStatus,
            Paragraph("This view does not start, stop, or restart the service or browsers. Stopping a server may stop tracked browsers, end in-memory tasks, and lose unsaved browser work."))));
        panel.Children.Add(Section("Getting started", Stack(
            Paragraph("1. Connect to a compatible local service. Use Check connection to test it."),
            Paragraph("2. Create a profile in the workspace. Proxy and identity attachments are optional, but verify your own configuration."),
            Paragraph("3. Launch a browser using a supported engine. Live cookies and fingerprint reports require a running browser."),
            Paragraph("4. You can inspect the panel skin, but applying changes is disabled. A themed launch needs a compatible pinned engine; it is not downloaded automatically."))));
        panel.Children.Add(Section("Windows release limitations", Stack(
            Paragraph("This is a new Windows client, not a claim of macOS parity or a production-ready release. The repository currently documents macOS packaging; a Windows installer, signing, service setup, and full Windows validation are not established here."),
            Paragraph("The current service's system-browser discovery uses macOS application paths, and the repository's engine-fetch script targets macOS and Linux. Do not assume Windows browser discovery or themed launch works without separate Windows support."),
            Paragraph("This view does not provide macOS-only preferences, server lifecycle controls, an engine installer, logs, or a persistent recent-exports list. Consult the repository README and build guide for the documented platforms."))));
        panel.Children.Add(Section("Privacy and safety", Stack(
            Paragraph("The local data root contains profile data and the API token. Keep both, and any exported archives, private. Never put the token in a URL."),
            Paragraph("Archives are unsigned; a checksum does not establish who created a file. Inspecting an archive does not prove it is safe."))));
        return panel;
    }

    private void ChooseArchive()
    {
        if (_busy) return;
        var dialog = new OpenFileDialog
        {
            Title = "Choose a Hollow profile archive",
            Filter = "ZIP archives (*.zip)|*.zip|All files (*.*)|*.*",
            CheckFileExists = true,
            Multiselect = false
        };
        if (dialog.ShowDialog() == true) _archivePath.Text = dialog.FileName;
    }

    private async Task InspectAsync()
    {
        var path = _archivePath.Text.Trim();
        if (path.Length == 0) return;
        _inspection.Text = "Inspecting archive…";
        await RunAsync(_archiveStatus, "Inspecting archive…", async api =>
        {
            var node = await api.SendAsync("POST", "/archives/inspect", new JsonObject { ["path"] = path });
            var obj = RequireObject(node);
            var version = RequiredNumber(obj, "manifestVersion");
            var name = RequiredString(obj, "profileName");
            var source = RequiredString(obj, "sourceProfileId");
            var count = RequiredNumber(obj, "fileCount");
            var identity = RequiredBool(obj, "hasIdentity");
            bool? proxyRequired = OptionalBool(obj, "proxyRequired");
            var proxy = proxyRequired switch
            {
                true => "Required or previously attached; direct launch may be blocked",
                false => "Not marked required or previously attached",
                null => "Not reported by this service"
            };
            return $"Metadata only — origin and safety are not verified.\nPath: {path}\nProfile: {name}\nSource ID: {source}\nManifest version: {version}\nFiles: {count}\nIdentity: {(identity ? "Present in archive; attachment cleared on import" : "None in archive")}\nProxy: {proxy}";
        }, result =>
        {
            // The path field is disabled during a request, but guard against programmatic edits.
            _inspection.Text = _archivePath.Text.Trim() == path ? result : "Archive path changed; inspect the current path again.";
            _archiveStatus.Text = "Inspection complete. The archive is still untrusted.";
        }, onFailure: () => _inspection.Text = "Inspection failed. Check the error and choose a file or try again.");
    }

    private async Task ImportAsync()
    {
        var path = _archivePath.Text.Trim();
        if (path.Length == 0 || _context.Api is null || _busy) return;
        var answer = MessageBox.Show(
            $"Import this archive as a NEW profile?\n\n{path}\n\nArchives are unsigned and may contain sensitive or untrusted data. Proxy and identity attachments are cleared. A previously attached or required proxy may still be required before direct launch.\n\nOnly continue if you trust this file.",
            "Confirm archive import", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No);
        if (answer != MessageBoxResult.Yes) return;
        await RunAsync(_archiveStatus, "Importing archive…", async api =>
        {
            var obj = RequireObject(await api.SendAsync("POST", "/archives/import", new JsonObject { ["path"] = path }));
            return (Name: RequiredString(obj, "name"), Id: RequiredString(obj, "id"));
        }, profile =>
        {
            _profilesReady = false;
            _archiveStatus.Text = $"Imported new profile: {profile.Name} ({profile.Id}). Refresh profiles in the workspace to see it.";
            _exportStatus.Text = "Profiles may have changed. Load profiles again before exporting.";
        }, mutation: true);
    }

    private async Task LoadProfilesAsync()
    {
        _profilesReady = false;
        UpdateEnabled();
        await RunAsync(_exportStatus, "Loading profiles and running status…", async api =>
        {
            var profilesNode = await api.SendAsync("GET", "/profiles");
            if (profilesNode is not JsonArray array) throw new InvalidDataException("The service returned an invalid profile list.");
            var options = new List<ProfileOption>();
            foreach (var item in array)
            {
                var obj = RequireObject(item);
                options.Add(new ProfileOption(RequiredString(obj, "id"), RequiredString(obj, "name")));
            }
            var running = RunningIds(await api.SendAsync("GET", "/running"));
            return (Options: options, Running: running);
        }, result =>
        {
            var oldId = (_profiles.SelectedItem as ProfileOption)?.Id;
            _profileOptions.Clear();
            _profileOptions.AddRange(result.Options);
            _running = result.Running;
            _profilesReady = true;
            PopulateProfiles(oldId ?? (!_profileChosenByUser ? _context.SelectedProfileId : null));
            _exportStatus.Text = result.Options.Count == 0
                ? "No profiles to export. Create or import a profile first."
                : "Select a stopped profile. Running status will be checked again before export.";
        });
    }

    private async Task ExportAsync()
    {
        if (!_profilesReady || _profiles.SelectedItem is not ProfileOption selected || _running.Contains(selected.Id)) return;
        await RunAsync(_exportStatus, "Checking the profile and exporting…", async api =>
        {
            // A recent list is only advisory; the server also enforces this at export time.
            var running = RunningIds(await api.SendAsync("GET", "/running"));
            if (running.Contains(selected.Id)) return new ExportOutcome(true, null, null, null, running);
            var response = RequireObject(await api.SendAsync("POST", $"/profiles/{Uri.EscapeDataString(selected.Id)}/export"));
            return new ExportOutcome(false, RequiredString(response, "path"), RequiredNumber(response, "bytes"), RequiredString(response, "sourceProfileId"), running);
        }, result =>
        {
            _running = result.Running;
            PopulateProfiles(selected.Id);
            _exportStatus.Text = result.RunningNow
                ? "The profile is running. Stop it before exporting."
                : $"Exported to service data root: {result.Path}\nSize: {result.Bytes} bytes\nSource profile ID: {result.SourceId}\nThe archive may contain sensitive profile data; keep it private.";
        }, mutation: true);
    }

    private async Task LoadSkinAsync()
    {
        await RunAsync(_appearanceStatus, "Loading appearance…", async api =>
            ReadSkin(await api.SendAsync("GET", "/appearance")), skin =>
        {
            var preserveDraft = _skinDirty;
            _serverSkin = skin;
            _skinReady = true;
            if (!preserveDraft) SetSkinPickers(skin);
            _skinDirty = CurrentSkin() != skin;
            _appearanceStatus.Text = _skinDirty
                ? "Server settings loaded. Your unsaved draft was preserved; review it before applying."
                : "Server settings loaded. No unsaved changes.";
        });
    }

    private async Task ApplySkinAsync()
    {
        var draft = CurrentSkin();
        if (!_skinReady || !_skinDirty || draft is null) return;
        await RunAsync(_appearanceStatus, "Applying skin…", async api =>
        {
            var body = new JsonObject { ["theme"] = draft.Theme, ["accent"] = draft.Accent, ["radius"] = draft.Radius, ["density"] = draft.Density };
            return ReadSkin(await api.SendAsync("PUT", "/appearance", body));
        }, saved =>
        {
            _serverSkin = saved;
            _skinReady = true;
            SetSkinPickers(saved);
            _skinDirty = false;
            _appearanceStatus.Text = "Skin saved by the service. Browser theme generation is best effort; a running browser must be relaunched.";
        }, mutation: true, onFailure: () =>
        {
            _skinReady = false;
            _skinDirty = true;
            _appearanceStatus.Text += " The service may have changed its in-memory skin even if saving failed. Load appearance to compare; your draft is preserved.";
        });
    }

    private void RevertSkin()
    {
        if (!_skinReady || !_skinDirty || _serverSkin is null || _busy) return;
        if (MessageBox.Show("Discard the unsaved appearance draft and restore the last loaded server settings?", "Discard appearance draft", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No) != MessageBoxResult.Yes) return;
        SetSkinPickers(_serverSkin);
        _skinDirty = false;
        _appearanceStatus.Text = "Draft reverted to the last loaded server settings.";
        UpdateEnabled();
    }

    private async Task CheckServerAsync()
    {
        await RunAsync(_serverStatus, "Checking local service…", async api =>
        {
            await api.VerifyHealthAsync();
            return true;
        }, _ => _serverStatus.Text = "The endpoint returned the expected health response. This does not prove the service's identity or Windows security.");
    }

    // One request at a time. Results from a previous connection must never update
    // the new workspace; only an explicit button click starts any request.
    private async Task RunAsync<T>(TextBlock status, string progress, Func<HollowApiClient, Task<T>> work, Action<T> success, bool mutation = false, Action? onFailure = null)
    {
        var api = _context.Api;
        if (api is null || _busy) return;
        var version = _connectionVersion;
        _busy = true;
        status.Text = progress;
        UpdateEnabled();
        try
        {
            var result = await work(api);
            if (IsCurrent(api, version)) success(result);
        }
        catch (Exception ex)
        {
            if (IsCurrent(api, version))
            {
                status.Text = $"Could not complete the request: {ex.Message}" +
                    (mutation ? " The operation may have completed; check the service before retrying." : "");
                onFailure?.Invoke();
            }
        }
        finally
        {
            if (IsCurrent(api, version))
            {
                _busy = false;
                UpdateEnabled();
            }
        }
    }

    private bool IsCurrent(HollowApiClient api, int version) =>
        version == _connectionVersion && ReferenceEquals(api, _context.Api);

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        if (!_subscribed)
        {
            _context.ConnectionChanged += ConnectionChanged;
            _context.SelectionChanged += SelectionChanged;
            _subscribed = true;
        }
        ReconcileConnection();
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        if (!_subscribed) return;
        _context.ConnectionChanged -= ConnectionChanged;
        _context.SelectionChanged -= SelectionChanged;
        _subscribed = false;
    }

    private void ConnectionChanged(object? sender, EventArgs e)
    {
        if (!Dispatcher.CheckAccess()) { Dispatcher.BeginInvoke(new Action(ReconcileConnection)); return; }
        ReconcileConnection();
    }

    private void ReconcileConnection()
    {
        if (ReferenceEquals(_observedApi, _context.Api))
        {
            UpdateConnectionText();
            UpdateEnabled();
            return;
        }
        _observedApi = _context.Api;
        _connectionVersion++;
        _busy = false;
        _profilesReady = false;
        _profileChosenByUser = false;
        _profileOptions.Clear();
        _running.Clear();
        PopulateProfiles(null);
        _inspection.Text = "Connection changed. Inspect the chosen path again on the current service.";
        _archiveStatus.Text = "The archive path is retained. Verify it is accessible to the current local service.";
        _exportStatus.Text = "Load profiles for the current service before exporting.";
        _serverStatus.Text = "Connection has not been checked in this view.";
        _serverSkin = null;
        _skinReady = false;
        if (!_skinDirty) SetSkinPickers(null);
        _appearanceStatus.Text = _skinDirty
            ? "Your unsaved draft is preserved. Load appearance from the current service and review it before applying."
            : "Load appearance from the current service.";
        UpdateConnectionText();
        UpdateEnabled();
    }

    private void SelectionChanged(object? sender, EventArgs e)
    {
        if (!Dispatcher.CheckAccess()) { Dispatcher.BeginInvoke(new Action(SyncWorkspaceSelection)); return; }
        SyncWorkspaceSelection();
    }

    private void SyncWorkspaceSelection()
    {
        if (!_profileChosenByUser && _profilesReady) PopulateProfiles(_context.SelectedProfileId);
        UpdateEnabled();
    }

    private void UpdateConnectionText()
    {
        _connection.Text = _context.Api is null
            ? "Offline — connect to a local service to use archive and appearance actions."
            : "Local service configured — use Check connection to verify it.";
        _dataRoot.Text = string.IsNullOrWhiteSpace(_context.DataRoot)
            ? "Data root: not available"
            : $"Data root: {_context.DataRoot}";
    }

    private void UpdateEnabled()
    {
        var connected = _context.Api is not null;
        var available = connected && !_busy;
        _browse.IsEnabled = !_busy;
        _archivePath.IsEnabled = !_busy;
        _inspect.IsEnabled = available && !string.IsNullOrWhiteSpace(_archivePath.Text);
        _import.IsEnabled = available && !string.IsNullOrWhiteSpace(_archivePath.Text);
        _loadProfiles.IsEnabled = available;
        _profiles.IsEnabled = available && _profilesReady && _profileOptions.Count > 0;
        _export.IsEnabled = available && _profilesReady && _profiles.SelectedItem is ProfileOption opt && !opt.Running;
        _loadAppearance.IsEnabled = available;
        foreach (var picker in new[] { _theme, _accent, _radius, _density }) picker.IsEnabled = available && _skinReady;
        _applyAppearance.IsEnabled = available && _skinReady && _skinDirty;
        _revertAppearance.IsEnabled = !_busy && _skinReady && _skinDirty && _serverSkin is not null;
        _checkServer.IsEnabled = available;
    }

    private void PopulateProfiles(string? wantedId)
    {
        _changingProfile = true;
        try
        {
            _profiles.Items.Clear();
            foreach (var profile in _profileOptions)
            {
                profile.Running = _running.Contains(profile.Id);
                _profiles.Items.Add(profile);
                if (profile.Id == wantedId) _profiles.SelectedItem = profile;
            }
        }
        finally { _changingProfile = false; }
    }

    private void SkinChanged()
    {
        if (_changingSkin) return;
        _skinDirty = CurrentSkin() != _serverSkin;
        _appearanceStatus.Text = _skinDirty ? "Unsaved appearance changes." : "No unsaved changes.";
        UpdateEnabled();
    }

    private Skin? CurrentSkin()
    {
        var theme = SelectedValue(_theme);
        var accent = SelectedValue(_accent);
        var radius = SelectedValue(_radius);
        var density = SelectedValue(_density);
        return theme is null || accent is null || radius is null || density is null ? null : new Skin(theme, accent, radius, density);
    }

    private void SetSkinPickers(Skin? skin)
    {
        _changingSkin = true;
        try
        {
            SelectValue(_theme, skin?.Theme);
            SelectValue(_accent, skin?.Accent);
            SelectValue(_radius, skin?.Radius);
            SelectValue(_density, skin?.Density);
        }
        finally { _changingSkin = false; }
    }

    private static Skin ReadSkin(JsonNode? node)
    {
        var obj = RequireObject(node);
        var skin = new Skin(RequiredString(obj, "theme"), RequiredString(obj, "accent"), RequiredString(obj, "radius"), RequiredString(obj, "density"));
        if (skin.Theme is not ("light" or "dark" or "auto") ||
            !SkinAccents.Values.Contains(skin.Accent) ||
            skin.Radius is not ("sharp" or "rounded" or "pill") ||
            skin.Density is not ("compact" or "comfortable"))
            throw new InvalidDataException("The service returned an unsupported appearance value.");
        return skin;
    }

    private static HashSet<string> RunningIds(JsonNode? node)
    {
        var obj = RequireObject(node);
        return new HashSet<string>(obj.Select(item => item.Key), StringComparer.Ordinal);
    }

    private static JsonObject RequireObject(JsonNode? node) => node as JsonObject ?? throw new InvalidDataException("The service returned an unexpected response.");

    private static string RequiredString(JsonObject obj, string key)
    {
        if (obj[key] is JsonValue value && value.TryGetValue<string>(out var text) && !string.IsNullOrEmpty(text)) return text;
        throw new InvalidDataException($"The service response is missing a valid {key}.");
    }

    private static string RequiredNumber(JsonObject obj, string key)
    {
        if (obj[key] is JsonValue value && value.TryGetValue<ulong>(out var number)) return number.ToString();
        throw new InvalidDataException($"The service response is missing a valid {key}.");
    }

    private static bool RequiredBool(JsonObject obj, string key) => OptionalBool(obj, key) ?? throw new InvalidDataException($"The service response is missing a valid {key}.");

    private static bool? OptionalBool(JsonObject obj, string key)
    {
        if (!obj.ContainsKey(key) || obj[key] is null) return null;
        if (obj[key] is JsonValue value && value.TryGetValue<bool>(out var result)) return result;
        throw new InvalidDataException($"The service response has an invalid {key}.");
    }

    private static string? SelectedValue(ComboBox picker) => (picker.SelectedItem as ComboBoxItem)?.Tag as string;
    private static void SelectValue(ComboBox picker, string? value) => picker.SelectedItem = picker.Items.Cast<ComboBoxItem>().FirstOrDefault(item => (string?)item.Tag == value);

    private static ComboBox Picker(string name, params string[] values) =>
        Picker(name, value => char.ToUpperInvariant(value[0]) + value[1..], values);

    // Shows a label for each value while keeping the wire value in Tag.
    private static ComboBox Picker(string name, Func<string, string> label, params string[] values)
    {
        var combo = new ComboBox { MinWidth = 180, Margin = new Thickness(0, 3, 0, 9) };
        AutomationProperties.SetName(combo, name);
        foreach (var value in values)
            combo.Items.Add(new ComboBoxItem { Content = label(value), Tag = value });
        return combo;
    }

    private static Button Button(string text, string accessibleName)
    {
        var button = new Button { Content = text, Margin = new Thickness(0, 2, 8, 8), Padding = new Thickness(12, 6, 12, 6), HorizontalAlignment = HorizontalAlignment.Left };
        AutomationProperties.SetName(button, accessibleName);
        return button;
    }

    private static TextBlock Status()
    {
        var text = new TextBlock { TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 3, 0, 8) };
        AutomationProperties.SetLiveSetting(text, AutomationLiveSetting.Polite);
        return text;
    }

    private static TextBlock Paragraph(string text, double size = 14, bool bold = false) => new()
    {
        Text = text, FontSize = size, FontWeight = bold ? FontWeights.SemiBold : FontWeights.Normal,
        TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 0, 0, 9)
    };

    private static StackPanel ContentPanel() => new() { Margin = new Thickness(4, 12, 4, 4), MaxWidth = 900, HorizontalAlignment = HorizontalAlignment.Stretch };
    private static StackPanel Stack(params UIElement[] elements)
    {
        var panel = new StackPanel();
        foreach (var element in elements) panel.Children.Add(element);
        return panel;
    }
    private static WrapPanel Buttons(params UIElement[] elements)
    {
        var panel = new WrapPanel();
        foreach (var element in elements) panel.Children.Add(element);
        return panel;
    }
    private static GroupBox Section(string title, UIElement content) => new() { Header = title, Content = content, Padding = new Thickness(12), Margin = new Thickness(0, 0, 0, 14) };
    private static StackPanel Field(string label, ComboBox picker) => Stack(new Label { Content = label, Target = picker }, picker);
    private static ScrollViewer Scroll(UIElement content) => new() { Content = content, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };

    private sealed record Skin(string Theme, string Accent, string Radius, string Density);
    private sealed record ExportOutcome(bool RunningNow, string? Path, string? Bytes, string? SourceId, HashSet<string> Running);
    private sealed class ProfileOption(string id, string name)
    {
        public string Id { get; } = id;
        public string Name { get; } = name;
        public bool Running { get; set; }
        public override string ToString() => Running ? $"{Name} (running)" : Name;
    }
}
