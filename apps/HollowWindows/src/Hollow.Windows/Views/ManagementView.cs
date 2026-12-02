using System.Diagnostics;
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
    private readonly ComboBox _tunnelProvider = new() { MinWidth = 280, Margin = new Thickness(0, 3, 0, 8) };
    private readonly TextBox _tunnelPublicUrl = new() { MinWidth = 320, Margin = new Thickness(0, 3, 0, 8) };
    private readonly PasswordBox _tunnelToken = new() { MinWidth = 320, Margin = new Thickness(0, 3, 0, 8) };
    private readonly Button _tunnelStart = Button("Start HTTPS Tunnel", "Start an HTTPS tunnel so iPhone/iPad Companion can communicate remotely");
    private readonly Button _tunnelStop = Button("Stop Tunnel", "Stop the active HTTPS tunnel and revoke its host immediately");
    private readonly Button _tunnelRefresh = Button("Refresh Tunnel Status", "Inspect active HTTPS tunnel status and available providers");
    private readonly Button _tunnelCopyUrl = Button("Copy HTTPS URL", "Copy the active HTTPS tunnel URL to the clipboard");
    private readonly TextBlock _tunnelStatus = Status();
    private string? _activeTunnelUrl;

    private readonly TextBox _pairDeviceName = new() { Text = "My iPhone", MinWidth = 220, Margin = new Thickness(0, 3, 0, 8) };
    private readonly TextBox _pairBaseUrl = new() { MinWidth = 320, Margin = new Thickness(0, 3, 0, 8) };
    private readonly TextBox _pairHostName = new() { Text = Environment.MachineName, MinWidth = 220, Margin = new Thickness(0, 3, 0, 8) };
    private readonly TextBox _pairUriOutput = new() { IsReadOnly = true, TextWrapping = TextWrapping.Wrap, MinHeight = 52, Margin = new Thickness(0, 4, 0, 8) };
    private readonly Button _pairMint = Button("Mint iOS Pairing URI", "Mint a least-privilege hlw_tok_ pairing URI for Hollow iOS");
    private readonly Button _pairCopy = Button("Copy hollow://pair URI", "Copy the pairing URI to the clipboard");
    private readonly Button _refreshTokens = Button("Refresh scoped tokens", "Load active hlw_tok_ scoped tokens");
    private readonly TextBlock _pairStatus = Status();
    private readonly StackPanel _tokensList = new();
    private readonly Button _cloudStatusBtn = Button("Refresh Cloud Vault status", "Check E2EE Cloud Vault status");
    private readonly Button _cloudPushBtn = Button("Push encrypted snapshot", "Encrypt locally with XChaCha20-Poly1305 and push to Cloud Vault");
    private readonly Button _cloudPullBtn = Button("Pull snapshot", "Pull and decrypt latest Cloud Vault snapshot");
    private readonly TextBlock _cloudStatus = Status();

    // Encrypted Cards & Presets Autofill Vault
    private readonly Button _autofillRefresh = Button("Refresh Cards & Presets", "Refresh encrypted cards, personal presets, pending fill approvals, and audit receipts");
    private readonly ComboBox _autofillKind = Picker("Preset kind", "card", "personal", "entity");
    private readonly TextBox _afAlias = new() { MinWidth = 180, Margin = new Thickness(0, 3, 0, 6) };
    private readonly TextBox _afLabel = new() { MinWidth = 220, Margin = new Thickness(0, 3, 0, 6) };
    private readonly PasswordBox _afCardNumber = new() { MinWidth = 240, Margin = new Thickness(0, 3, 0, 6) };
    private readonly PasswordBox _afCardCvv = new() { MinWidth = 100, Margin = new Thickness(0, 3, 0, 6) };
    private readonly TextBox _afCardExp = new() { MinWidth = 120, Margin = new Thickness(0, 3, 0, 6) };
    private readonly TextBox _afCapUsd = new() { MinWidth = 140, Margin = new Thickness(0, 3, 0, 6) };
    private readonly TextBox _afFullName = new() { MinWidth = 220, Margin = new Thickness(0, 3, 0, 6) };
    private readonly TextBox _afEmail = new() { MinWidth = 240, Margin = new Thickness(0, 3, 0, 6) };
    private readonly TextBox _afPhone = new() { MinWidth = 180, Margin = new Thickness(0, 3, 0, 6) };
    private readonly TextBox _afAddress = new() { MinWidth = 280, Margin = new Thickness(0, 3, 0, 6) };
    private readonly TextBox _afCityPostal = new() { MinWidth = 220, Margin = new Thickness(0, 3, 0, 6) };
    private readonly PasswordBox _afTaxId = new() { MinWidth = 200, Margin = new Thickness(0, 3, 0, 6) };
    private readonly Button _afSave = Button("Seal & Save Encrypted Preset", "Encrypt and store card, personal detail, or entity preset");
    private readonly Button _afOpenCheckout = Button("Practice Checkout", "Open offline loopback practice checkout");
    private readonly Button _afOpenPersonal = Button("Practice Personal Form", "Open offline loopback personal details form");
    private readonly Button _afOpenKyc = Button("Practice KYC Upload", "Open offline loopback blind KYC upload sandbox");
    private readonly TextBlock _autofillStatus = Status();
    private readonly StackPanel _autofillApprovalsList = new();
    private readonly StackPanel _autofillPresetsList = new();
    private readonly StackPanel _autofillReceiptsList = new();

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
        PopulateTunnelProviders();
        _tunnelStart.Click += async (_, _) => await StartTunnelAsync();
        _tunnelStop.Click += async (_, _) => await StopTunnelAsync();
        _tunnelRefresh.Click += async (_, _) => await RefreshTunnelAsync();
        _tunnelCopyUrl.Click += (_, _) =>
        {
            if (!string.IsNullOrWhiteSpace(_activeTunnelUrl))
            {
                Clipboard.SetText(_activeTunnelUrl);
                _tunnelStatus.Text = $"Copied HTTPS tunnel URL: {_activeTunnelUrl}";
            }
        };
        _pairMint.Click += async (_, _) => await MintCompanionPairAsync();
        _pairCopy.Click += (_, _) =>
        {
            if (!string.IsNullOrWhiteSpace(_pairUriOutput.Text))
            {
                Clipboard.SetText(_pairUriOutput.Text);
                _pairStatus.Text = "Copied hollow://pair URI to clipboard. Paste or scan in Hollow iOS → Vault → Pair Desktop Host.";
            }
        };
        _refreshTokens.Click += async (_, _) => await LoadScopedTokensAsync();
        _cloudStatusBtn.Click += async (_, _) => await RefreshCloudSyncAsync();
        _cloudPushBtn.Click += async (_, _) => await PushCloudSyncAsync();
        _cloudPullBtn.Click += async (_, _) => await PullCloudSyncAsync();
        SelectValue(_autofillKind, "card");
        _autofillRefresh.Click += async (_, _) => await RefreshAutofillVaultAsync();
        _afSave.Click += async (_, _) => await SaveAutofillPresetAsync();
        _afOpenCheckout.Click += (_, _) => OpenPracticePath("/practice/checkout");
        _afOpenPersonal.Click += (_, _) => OpenPracticePath("/practice/personal-form");
        _afOpenKyc.Click += (_, _) => OpenPracticePath("/practice/kyc-upload");

        var tabs = new TabControl();
        tabs.Items.Add(new TabItem { Header = "Cards & Presets", Content = Scroll(AutofillVaultContent()) });
        tabs.Items.Add(new TabItem { Header = "iOS Companion & Tokens", Content = Scroll(CompanionContent()) });
        tabs.Items.Add(new TabItem { Header = "Cloud Vault (E2EE)", Content = Scroll(CloudVaultContent()) });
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
        _tunnelProvider.IsEnabled = available;
        _tunnelPublicUrl.IsEnabled = available;
        _tunnelToken.IsEnabled = available;
        _tunnelStart.IsEnabled = available;
        _tunnelStop.IsEnabled = available && !string.IsNullOrWhiteSpace(_activeTunnelUrl);
        _tunnelRefresh.IsEnabled = available;
        _tunnelCopyUrl.IsEnabled = !string.IsNullOrWhiteSpace(_activeTunnelUrl);
        _pairMint.IsEnabled = available && !string.IsNullOrWhiteSpace(_pairDeviceName.Text);
        _pairCopy.IsEnabled = !string.IsNullOrWhiteSpace(_pairUriOutput.Text);
        _refreshTokens.IsEnabled = available;
        _cloudStatusBtn.IsEnabled = available;
        _cloudPushBtn.IsEnabled = available;
        _cloudPullBtn.IsEnabled = available;
        _autofillRefresh.IsEnabled = available;
        _afSave.IsEnabled = available;
        _afOpenCheckout.IsEnabled = connected;
        _afOpenPersonal.IsEnabled = connected;
        _afOpenKyc.IsEnabled = connected;
    }

    private UIElement AutofillVaultContent()
    {
        var panel = ContentPanel();
        panel.Children.Add(Paragraph("Cards & Personal Detail Presets (Encrypted Vault)", 20, true));
        panel.Children.Add(Paragraph("Cards, personal detail presets, and business entities are sealed with XChaCha20-Poly1305. Agents only ever see a label, handle, and masked summary (last 4 digits). Every fill requires your explicit approval, and Hollow freezes clicks after card fills so orders are never submitted automatically."));

        panel.Children.Add(Section("1. Pending Fill Approvals (Fill Only — Never Submits)", Stack(
            Buttons(_autofillRefresh),
            _autofillStatus,
            _autofillApprovalsList)));

        panel.Children.Add(Section("2. Add Encrypted Card, Personal Preset, or Business Entity", Stack(
            Field("Preset type (card / personal / entity)", _autofillKind),
            new Label { Content = "Alias (e.g. work_visa or home_shipping)", Target = _afAlias }, _afAlias,
            new Label { Content = "Display label (e.g. Work Visa or Home Address)", Target = _afLabel }, _afLabel,
            new Label { Content = "Card number (for Card presets — Luhn checked, sealed, never shown again)", Target = _afCardNumber }, _afCardNumber,
            new Label { Content = "CVV (for Card presets)", Target = _afCardCvv }, _afCardCvv,
            new Label { Content = "Card expiry MM/YYYY & optional per-fill USD cap (e.g. 12/2030)", Target = _afCardExp }, _afCardExp,
            new Label { Content = "Per-fill spend cap USD (optional, e.g. 150.00)", Target = _afCapUsd }, _afCapUsd,
            new Label { Content = "Full name / Legal entity name", Target = _afFullName }, _afFullName,
            new Label { Content = "Email / Billing email", Target = _afEmail }, _afEmail,
            new Label { Content = "Phone", Target = _afPhone }, _afPhone,
            new Label { Content = "Street address", Target = _afAddress }, _afAddress,
            new Label { Content = "City, Postal Code (e.g. San Francisco, 94107)", Target = _afCityPostal }, _afCityPostal,
            new Label { Content = "Tax ID / ABN / EIN (for Entity presets)", Target = _afTaxId }, _afTaxId,
            Buttons(_afSave))));

        panel.Children.Add(Section("3. Saved Encrypted Presets (Blind Summaries Only)", _autofillPresetsList));

        panel.Children.Add(Section("4. Offline Practice Sandbox (Loopback 127.0.0.1 Only)", Stack(
            Paragraph("Verify card fills, total-change mutation abort, personal form filling, and KYC uploads safely on loopback without touching real checkout pages."),
            Buttons(_afOpenCheckout, _afOpenPersonal, _afOpenKyc))));

        panel.Children.Add(Section("5. Recent Fill Audit Receipts (Metadata Only)", _autofillReceiptsList));
        return panel;
    }

    private void OpenPracticePath(string path)
    {
        if (_context.Api is null) return;
        try
        {
            var url = new Uri(_context.Api.BaseUri, path).ToString();
            Process.Start(new ProcessStartInfo(url) { UseShellExecute = true });
        }
        catch (Exception ex)
        {
            _autofillStatus.Text = $"Could not open practice sandbox: {ex.Message}";
        }
    }

    private async Task RefreshAutofillVaultAsync()
    {
        await RunAsync(_autofillStatus, "Refreshing encrypted cards, presets, and approvals…", async api =>
        {
            var presets = await api.ListAutofillPresetsAsync();
            var approvals = await api.ListPendingFillApprovalsAsync();
            var receipts = await api.ListAutofillReceiptsAsync(15);
            return (Presets: presets, Approvals: approvals, Receipts: receipts);
        }, data =>
        {
            _autofillApprovalsList.Children.Clear();
            if (data.Approvals.Count == 0)
            {
                _autofillApprovalsList.Children.Add(Paragraph("No pending fill approvals right now."));
            }
            else
            {
                foreach (var app in data.Approvals)
                {
                    var approveBtn = Button("Approve Fill Only (Never Submit)", $"Approve fill for {app.PresetLabel}");
                    approveBtn.IsEnabled = !app.HardBlocked;
                    approveBtn.Click += async (_, _) => await ApproveFillAsync(app);
                    var rejectBtn = Button("Reject", $"Reject fill for {app.PresetLabel}");
                    rejectBtn.Click += async (_, _) => await RejectFillAsync(app);
                    var info = $"{app.PresetLabel} ({app.PresetSummary}) on {app.Origin}"
                        + (string.IsNullOrWhiteSpace(app.VisibleTotal) ? "" : $" · Total {app.VisibleTotal}")
                        + (app.GuardrailMessages.Count == 0 ? "" : "\n" + string.Join("\n", app.GuardrailMessages));
                    _autofillApprovalsList.Children.Add(Stack(Paragraph(info, 13, true), Buttons(approveBtn, rejectBtn)));
                }
            }

            _autofillPresetsList.Children.Clear();
            if (data.Presets.Count == 0)
            {
                _autofillPresetsList.Children.Add(Paragraph("No encrypted cards or personal detail presets saved yet."));
            }
            else
            {
                foreach (var p in data.Presets)
                {
                    var delBtn = Button("Delete", $"Delete {p.Label}");
                    delBtn.Click += async (_, _) => await DeleteAutofillPresetAsync(p.Id, p.Label);
                    var capText = p.MaxAmountCents is ulong c ? $" · Cap ${(c / 100.0):0.00}" : "";
                    _autofillPresetsList.Children.Add(Stack(
                        Paragraph($"{p.Label} [{p.Kind.ToUpperInvariant()}] {p.Handle} · {p.MaskedSummary ?? "encrypted"}{capText}"),
                        delBtn));
                }
            }

            _autofillReceiptsList.Children.Clear();
            if (data.Receipts.Count == 0)
            {
                _autofillReceiptsList.Children.Add(Paragraph("No fill receipts recorded yet."));
            }
            else
            {
                foreach (var r in data.Receipts)
                {
                    _autofillReceiptsList.Children.Add(Paragraph(
                        $"[{r.Status.ToUpperInvariant()}] {r.PresetLabel} on {r.Origin} · {r.FieldCount} field(s) · via {r.ApprovalSource}"));
                }
            }

            _autofillStatus.Text = $"Loaded {data.Presets.Count} encrypted preset(s), {data.Approvals.Count} pending approval(s), {data.Receipts.Count} receipt(s).";
        });
    }

    private async Task SaveAutofillPresetAsync()
    {
        var kind = SelectedValue(_autofillKind) ?? "card";
        var alias = _afAlias.Text.Trim();
        var label = _afLabel.Text.Trim();
        if (string.IsNullOrWhiteSpace(alias) || string.IsNullOrWhiteSpace(label))
        {
            _autofillStatus.Text = "Alias and label are required.";
            return;
        }
        var body = new JsonObject
        {
            ["kind"] = kind,
            ["alias"] = alias,
            ["label"] = label
        };
        if (kind == "card")
        {
            body["card_number"] = _afCardNumber.Password;
            if (!string.IsNullOrWhiteSpace(_afCardCvv.Password)) body["card_cvv"] = _afCardCvv.Password;
            if (!string.IsNullOrWhiteSpace(_afFullName.Text)) body["cardholder_name"] = _afFullName.Text.Trim();
            var expParts = _afCardExp.Text.Trim().Split('/');
            if (expParts.Length == 2 && int.TryParse(expParts[0], out var mm) && int.TryParse(expParts[1], out var yyyy))
            {
                body["card_exp_month"] = mm;
                body["card_exp_year"] = yyyy;
            }
            if (double.TryParse(_afCapUsd.Text.Trim(), out var capDollars) && capDollars > 0)
                body["max_amount_cents"] = (ulong)Math.Round(capDollars * 100.0);
        }
        else if (kind == "personal")
        {
            if (!string.IsNullOrWhiteSpace(_afFullName.Text)) body["full_name"] = _afFullName.Text.Trim();
            if (!string.IsNullOrWhiteSpace(_afEmail.Text)) body["email"] = _afEmail.Text.Trim();
            if (!string.IsNullOrWhiteSpace(_afPhone.Text)) body["phone"] = _afPhone.Text.Trim();
            if (!string.IsNullOrWhiteSpace(_afAddress.Text)) body["address_line1"] = _afAddress.Text.Trim();
            var cityZip = _afCityPostal.Text.Split(',', 2);
            if (cityZip.Length >= 1 && !string.IsNullOrWhiteSpace(cityZip[0])) body["city"] = cityZip[0].Trim();
            if (cityZip.Length == 2 && !string.IsNullOrWhiteSpace(cityZip[1])) body["postal_code"] = cityZip[1].Trim();
        }
        else if (kind == "entity")
        {
            if (!string.IsNullOrWhiteSpace(_afFullName.Text)) body["legal_name"] = _afFullName.Text.Trim();
            if (!string.IsNullOrWhiteSpace(_afTaxId.Password)) body["tax_id"] = _afTaxId.Password.Trim();
            if (!string.IsNullOrWhiteSpace(_afEmail.Text)) body["billing_email"] = _afEmail.Text.Trim();
            if (!string.IsNullOrWhiteSpace(_afPhone.Text)) body["billing_phone"] = _afPhone.Text.Trim();
        }

        await RunAsync(_autofillStatus, "Sealing encrypted preset…", async api =>
            await api.CreateAutofillPresetAsync(body),
            async created =>
            {
                _afCardNumber.Clear();
                _afCardCvv.Clear();
                _afTaxId.Clear();
                _afAlias.Clear();
                _afLabel.Clear();
                _autofillStatus.Text = $"Sealed encrypted preset {created.Handle} ({created.MaskedSummary ?? created.Label}).";
                await RefreshAutofillVaultAsync();
            }, mutation: true);
    }

    private async Task DeleteAutofillPresetAsync(string id, string label)
    {
        await RunAsync(_autofillStatus, $"Deleting {label}…", async api =>
        {
            await api.DeleteAutofillPresetAsync(id);
            return true;
        }, async _ =>
        {
            _autofillStatus.Text = $"Deleted encrypted preset {label}.";
            await RefreshAutofillVaultAsync();
        }, mutation: true);
    }

    private async Task ApproveFillAsync(PendingFillApprovalSummary app)
    {
        await RunAsync(_autofillStatus, $"Approving blind fill for {app.PresetLabel}…", async api =>
            await api.ApproveFillAsync(app.Id, app.Nonce, app.DefaultFieldKeys, app.Origin, app.VisibleTotal, app.DomFormHash),
            async res =>
            {
                _autofillStatus.Text = res.PostCardClickFrozen
                    ? $"Filled {app.PresetLabel} ({res.FieldCount} field(s)). Non-submit freeze ACTIVE — review and click Pay yourself."
                    : $"Filled {app.PresetLabel} ({res.FieldCount} field(s)) with Post-Fill Redaction active.";
                await RefreshAutofillVaultAsync();
            }, mutation: true);
    }

    private async Task RejectFillAsync(PendingFillApprovalSummary app)
    {
        await RunAsync(_autofillStatus, $"Declining fill for {app.PresetLabel}…", async api =>
        {
            await api.RejectFillAsync(app.Id, "Declined on Windows desktop");
            return true;
        }, async _ =>
        {
            _autofillStatus.Text = $"Declined fill request for {app.PresetLabel}.";
            await RefreshAutofillVaultAsync();
        }, mutation: true);
    }

    private UIElement CompanionContent()
    {
        var panel = ContentPanel();
        panel.Children.Add(Paragraph("HTTPS Tunnel & Hollow for iOS / iPadOS", 20, true));
        panel.Children.Add(Paragraph("Run the local loopback server behind a CA-trusted HTTPS tunnel (Cloudflare Quick Tunnel, Named Tunnel, Tailscale Serve/Funnel, or custom reverse proxy) so Hollow on iPhone / iPad can communicate over Wi-Fi or 5G. /panel and root api.token stay strictly loopback-only; only hlw_tok_ scoped companion tokens are admitted over the tunnel."));
        panel.Children.Add(Section("1. HTTPS Tunnel (remote iPhone connectivity)", Stack(
            new Label { Content = "Tunnel provider", Target = _tunnelProvider }, _tunnelProvider,
            new Label { Content = "Public HTTPS URL (required for Named Tunnel or Custom HTTPS)", Target = _tunnelPublicUrl }, _tunnelPublicUrl,
            new Label { Content = "Cloudflare Tunnel Token (Named Tunnel only — passed via TUNNEL_TOKEN env)", Target = _tunnelToken }, _tunnelToken,
            Buttons(_tunnelStart, _tunnelStop, _tunnelRefresh, _tunnelCopyUrl),
            _tunnelStatus)));
        panel.Children.Add(Section("2. Generate iPhone / iPad pairing URI", Stack(
            new Label { Content = "iOS device label", Target = _pairDeviceName }, _pairDeviceName,
            new Label { Content = "Reachable Companion HTTPS URL (auto-uses active HTTPS tunnel when blank)", Target = _pairBaseUrl }, _pairBaseUrl,
            new Label { Content = "Windows host display name", Target = _pairHostName }, _pairHostName,
            Buttons(_pairMint, _pairCopy),
            _pairUriOutput,
            _pairStatus)));
        panel.Children.Add(Section("3. Active scoped tokens (hlw_tok_)", Stack(
            Paragraph("Inspect and revoke active automation or mobile companion tokens instantly."),
            _refreshTokens,
            _tokensList)));
        return panel;
    }

    private void PopulateTunnelProviders()
    {
        _tunnelProvider.Items.Clear();
        _tunnelProvider.Items.Add(new ComboBoxItem { Content = "Cloudflare Quick HTTPS Tunnel (zero-account)", Tag = "cloudflared_quick" });
        _tunnelProvider.Items.Add(new ComboBoxItem { Content = "Cloudflare Named Tunnel (custom domain)", Tag = "cloudflared_token" });
        _tunnelProvider.Items.Add(new ComboBoxItem { Content = "Tailscale Serve (private Tailnet HTTPS)", Tag = "tailscale_serve" });
        _tunnelProvider.Items.Add(new ComboBoxItem { Content = "Tailscale Funnel (public HTTPS)", Tag = "tailscale_funnel" });
        _tunnelProvider.Items.Add(new ComboBoxItem { Content = "Custom HTTPS Reverse Proxy", Tag = "custom_https" });
        _tunnelProvider.SelectedIndex = 0;
        _tunnelStatus.Text = "Tunnel offline (loopback only). Click Start HTTPS Tunnel to expose scoped companion endpoints over HTTPS.";
    }

    private async Task RefreshTunnelAsync()
    {
        var api = _context.Api;
        if (api is null || _busy) return;
        _busy = true; UpdateEnabled();
        try
        {
            ApplyTunnelStatus(await api.GetTunnelStatusAsync());
        }
        catch (Exception ex) { _tunnelStatus.Text = "Could not fetch tunnel status: " + ex.Message; }
        finally { _busy = false; UpdateEnabled(); }
    }

    private async Task StartTunnelAsync()
    {
        var api = _context.Api;
        if (api is null || _busy) return;
        var provider = (_tunnelProvider.SelectedItem as ComboBoxItem)?.Tag as string ?? "cloudflared_quick";
        _busy = true;
        _tunnelStatus.Text = $"Starting HTTPS tunnel ({provider})…";
        UpdateEnabled();
        try
        {
            var status = await api.StartTunnelAsync(provider, _tunnelPublicUrl.Text.Trim(), _tunnelToken.Password.Trim());
            _tunnelToken.Clear();
            ApplyTunnelStatus(status);
            _context.Report(status.PublicUrl is not null ? $"HTTPS tunnel active: {status.PublicUrl}" : "HTTPS tunnel started.");
        }
        catch (Exception ex) { _tunnelStatus.Text = "HTTPS tunnel failed to start: " + ex.Message; }
        finally { _busy = false; UpdateEnabled(); }
    }

    private async Task StopTunnelAsync()
    {
        var api = _context.Api;
        if (api is null || _busy) return;
        _busy = true;
        _tunnelStatus.Text = "Stopping HTTPS tunnel and revoking host…";
        UpdateEnabled();
        try
        {
            ApplyTunnelStatus(await api.StopTunnelAsync());
            _context.Report("HTTPS tunnel stopped.");
        }
        catch (Exception ex) { _tunnelStatus.Text = "Could not stop tunnel: " + ex.Message; }
        finally { _busy = false; UpdateEnabled(); }
    }

    private void ApplyTunnelStatus(TunnelStatusSummary status)
    {
        _activeTunnelUrl = status.Active ? status.PublicUrl : null;
        if (status.Active && !string.IsNullOrWhiteSpace(status.PublicUrl))
        {
            _pairBaseUrl.Text = status.PublicUrl;
            _tunnelStatus.Text = $"LIVE ({status.Provider}): {status.PublicUrl} → 127.0.0.1:{status.LocalPort} (scoped hlw_tok_ only).";
        }
        else
        {
            var err = string.IsNullOrWhiteSpace(status.LastError) ? "" : $" Last error: {status.LastError}";
            _tunnelStatus.Text = $"Tunnel offline (loopback 127.0.0.1:{status.LocalPort} only).{err}";
        }
    }

    private UIElement CloudVaultContent()
    {
        var panel = ContentPanel();
        panel.Children.Add(Paragraph("Zero-Knowledge Cloud Vault (XChaCha20-Poly1305)", 20, true));
        panel.Children.Add(Paragraph("Syncs encrypted playbooks, profiles, @vault secrets, and agent memories across macOS, Windows, and iOS via Hollow Cloud, BYO S3/R2, or encrypted local folders — with a 15-minute Active-Profile Lease Guard preventing split-brain launches."));
        panel.Children.Add(Section("Sync controls", Stack(
            Buttons(_cloudStatusBtn, _cloudPushBtn, _cloudPullBtn),
            _cloudStatus)));
        return panel;
    }

    private async Task MintCompanionPairAsync()
    {
        var api = _context.Api;
        if (api is null || _busy) return;
        _busy = true; UpdateEnabled();
        try
        {
            var res = await api.PairCompanionDeviceAsync(_pairDeviceName.Text.Trim(), _pairBaseUrl.Text.Trim(), _pairHostName.Text.Trim());
            _pairUriOutput.Text = res.PairingUri;
            _pairStatus.Text = $"Minted scoped token ({res.TokenId}) for {res.DeviceName}. Expires: {res.ExpiresAt ?? "30 days"}.";
            _context.Report($"Minted iOS companion token for {res.DeviceName}");
            await LoadScopedTokensInternalAsync(api);
        }
        catch (Exception ex) { _pairStatus.Text = "Pairing mint failed: " + ex.Message; }
        finally { _busy = false; UpdateEnabled(); }
    }

    private async Task LoadScopedTokensAsync()
    {
        var api = _context.Api;
        if (api is null || _busy) return;
        _busy = true; UpdateEnabled();
        try { await LoadScopedTokensInternalAsync(api); }
        catch (Exception ex) { _pairStatus.Text = "Could not list scoped tokens: " + ex.Message; }
        finally { _busy = false; UpdateEnabled(); }
    }

    private async Task LoadScopedTokensInternalAsync(HollowApiClient api)
    {
        var node = await api.ListScopedTokensAsync();
        _tokensList.Children.Clear();
        if (node is not JsonArray arr || arr.Count == 0)
        {
            _tokensList.Children.Add(Paragraph("No active scoped tokens."));
            return;
        }
        foreach (var item in arr.OfType<JsonObject>())
        {
            var id = item["id"]?.GetValue<string>() ?? "";
            var name = item["name"]?.GetValue<string>() ?? id;
            var exp = item["expires_at"]?.GetValue<string>() ?? "no expiry";
            var row = new WrapPanel { Margin = new Thickness(0, 3, 0, 3) };
            row.Children.Add(new TextBlock { Text = $"{name} ({id}) · exp: {exp}", VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 10, 0) });
            var revoke = Button("Revoke", $"Revoke token {name}");
            revoke.Click += async (_, _) =>
            {
                try
                {
                    await api.RevokeScopedTokenAsync(id);
                    _pairStatus.Text = $"Revoked token {name}.";
                    await LoadScopedTokensInternalAsync(api);
                }
                catch (Exception ex) { _pairStatus.Text = "Revoke failed: " + ex.Message; }
            };
            row.Children.Add(revoke);
            _tokensList.Children.Add(row);
        }
    }

    private async Task RefreshCloudSyncAsync()
    {
        var api = _context.Api;
        if (api is null || _busy) return;
        _busy = true; UpdateEnabled();
        try
        {
            var node = await api.GetCloudSyncStatusAsync();
            _cloudStatus.Text = node is JsonObject obj
                ? $"Configured: {obj["configured"]} · Provider: {obj["provider"] ?? "none"} · Revision: {obj["last_revision"] ?? "0"} · Active leases: {(obj["active_leases"] as JsonArray)?.Count ?? 0}"
                : "Cloud Vault status loaded.";
        }
        catch (Exception ex) { _cloudStatus.Text = "Cloud Vault status failed: " + ex.Message; }
        finally { _busy = false; UpdateEnabled(); }
    }

    private async Task PushCloudSyncAsync()
    {
        var api = _context.Api;
        if (api is null || _busy) return;
        _busy = true; UpdateEnabled();
        try
        {
            var node = await api.PushCloudSyncAsync();
            _cloudStatus.Text = $"Encrypted snapshot pushed: {node?.ToJsonString() ?? "ok"}";
            _context.Report("Cloud Vault snapshot pushed.");
        }
        catch (Exception ex) { _cloudStatus.Text = "Push failed: " + ex.Message; }
        finally { _busy = false; UpdateEnabled(); }
    }

    private async Task PullCloudSyncAsync()
    {
        var api = _context.Api;
        if (api is null || _busy) return;
        _busy = true; UpdateEnabled();
        try
        {
            var node = await api.PullCloudSyncAsync();
            _cloudStatus.Text = $"Encrypted snapshot pulled: {node?.ToJsonString() ?? "ok"}";
            _context.Report("Cloud Vault snapshot pulled.");
        }
        catch (Exception ex) { _cloudStatus.Text = "Pull failed: " + ex.Message; }
        finally { _busy = false; UpdateEnabled(); }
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
