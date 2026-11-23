using System.Diagnostics;
using System.Globalization;
using System.Net.Sockets;
using System.Text.Json.Nodes;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using Hollow.Core;

namespace Hollow.Windows.Views;

/// <summary>Reusable proxy and geo-identity libraries for the connected workspace.</summary>
public sealed class ConnectionsView : UserControl
{
    private readonly WorkspaceContext _context;
    private readonly LibraryTab _proxies;
    private readonly LibraryTab _identities;
    private HollowApiClient? _observedApi;
    private bool _subscribed;
    private int _connectionVersion;

    public ConnectionsView(WorkspaceContext context)
    {
        _context = context ?? throw new ArgumentNullException(nameof(context));
        _proxies = new LibraryTab(context, true);
        _identities = new LibraryTab(context, false);

        var tabs = new TabControl { Margin = new Thickness(12) };
        AutomationProperties.SetName(tabs, "Connection libraries");
        tabs.Items.Add(new TabItem { Header = "Proxies", Content = _proxies });
        tabs.Items.Add(new TabItem { Header = "Geo identities", Content = _identities });
        Content = tabs;

        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        if (!_subscribed)
        {
            _context.ConnectionChanged += OnConnectionChanged;
            _subscribed = true;
        }
        SynchronizeConnection();
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        if (_subscribed)
        {
            _context.ConnectionChanged -= OnConnectionChanged;
            _subscribed = false;
        }
    }

    private void OnConnectionChanged(object? sender, EventArgs e)
    {
        if (!Dispatcher.CheckAccess())
        {
            Dispatcher.BeginInvoke(new Action(SynchronizeConnection));
            return;
        }
        SynchronizeConnection();
    }

    private void SynchronizeConnection()
    {
        if (!ReferenceEquals(_observedApi, _context.Api))
        {
            _observedApi = _context.Api;
            _connectionVersion++;
            _proxies.ConnectionChanged(_connectionVersion);
            _identities.ConnectionChanged(_connectionVersion);
        }
        else
        {
            _ = _proxies.RefreshAsync();
            _ = _identities.RefreshAsync();
        }
    }

    private sealed class LibraryTab : Grid
    {
        private readonly WorkspaceContext _context;
        private readonly bool _proxy;
        private readonly List<Entry> _entries = new();
        private List<ProfileReference>? _profiles;
        private readonly Dictionary<string, Control> _fields = new();
        private readonly TextBlock _status = Message();
        private readonly TextBlock _filterNote = Message();
        private readonly TextBlock _editorHeading = Message();
        private readonly TextBlock _editorNote = Message();
        private readonly TextBlock _formMessage = Message();
        private readonly TextBox _search = new();
        private readonly ListBox _list = new();
        private readonly StackPanel _form = new();
        private readonly Button _newButton = Button("New");
        private readonly Button _refreshButton = Button("Refresh");
        private readonly Button _saveButton = Button("Save");
        private readonly Button _deleteButton = Button("Delete");
        private readonly Button _cancelButton = Button("Close editor");
        private readonly Button _testButton = Button("Test typed TCP");
        private bool _suppress;
        private bool _dirty;
        private bool _hasDraft;
        private bool _hadCredentials;
        private bool _busy;
        private int _version;
        private int _draftVersion;
        private string? _activeId;

        private string CollectionPath => _proxy ? "/proxies" : "/identities";
        private string Singular => _proxy ? "proxy" : "identity";
        private bool DraftIsCurrent => _hasDraft && _draftVersion == _version;

        public LibraryTab(WorkspaceContext context, bool proxy)
        {
            _context = context;
            _proxy = proxy;
            ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(260) });
            ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            var left = new DockPanel { Margin = new Thickness(0, 0, 12, 0) };
            var leftTop = new StackPanel();
            leftTop.Children.Add(Heading(proxy ? "Proxy library" : "Geo identity library"));
            var listButtons = new WrapPanel { Margin = new Thickness(0, 8, 0, 4) };
            _newButton.Content = proxy ? "New proxy" : "New identity";
            listButtons.Children.Add(_newButton);
            listButtons.Children.Add(_refreshButton);
            leftTop.Children.Add(listButtons);
            leftTop.Children.Add(LabelFor("Filter library", _search));
            AutomationProperties.SetName(_search, proxy ? "Filter proxies" : "Filter identities");
            _search.Margin = new Thickness(0, 0, 0, 8);
            leftTop.Children.Add(_search);
            _status.Margin = new Thickness(0, 0, 0, 8);
            leftTop.Children.Add(_status);
            _filterNote.Margin = new Thickness(0, 0, 0, 8);
            leftTop.Children.Add(_filterNote);
            DockPanel.SetDock(leftTop, Dock.Top);
            left.Children.Add(leftTop);
            AutomationProperties.SetName(_list, proxy ? "Proxies" : "Geo identities");
            left.Children.Add(_list);
            SetColumn(left, 0);
            Children.Add(left);

            var right = new DockPanel();
            var footer = new WrapPanel { Margin = new Thickness(0, 10, 0, 0) };
            footer.Children.Add(_saveButton);
            footer.Children.Add(_cancelButton);
            footer.Children.Add(_deleteButton);
            if (_proxy) footer.Children.Add(_testButton);
            DockPanel.SetDock(footer, Dock.Bottom);
            right.Children.Add(footer);
            var scroll = new ScrollViewer
            {
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
                HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
                Content = _form
            };
            right.Children.Add(scroll);
            SetColumn(right, 1);
            Children.Add(right);

            _editorHeading.FontSize = 19;
            _editorHeading.FontWeight = FontWeights.SemiBold;
            _editorHeading.Margin = new Thickness(0, 0, 0, 8);
            _form.Children.Add(_editorHeading);
            _editorNote.Margin = new Thickness(0, 0, 0, 10);
            _form.Children.Add(_editorNote);
            if (proxy) BuildProxyFields(); else BuildIdentityFields();
            _formMessage.Margin = new Thickness(0, 8, 0, 0);
            _form.Children.Add(_formMessage);

            _newButton.Click += (_, _) => NewDraft();
            _refreshButton.Click += async (_, _) => await RefreshAsync();
            _saveButton.Click += async (_, _) => await SaveAsync();
            _deleteButton.Click += async (_, _) => await DeleteAsync();
            _cancelButton.Click += (_, _) => CloseDraft();
            _testButton.Click += async (_, _) => await TestTcpAsync();
            _search.TextChanged += (_, _) => RenderList();
            _list.SelectionChanged += (_, _) => SelectionChanged();
            _status.Text = "Offline. Connect to a local Hollow service to load the library.";
            UpdateEditor();
            UpdateControls();
        }

        public void ConnectionChanged(int version)
        {
            _version = version;
            _busy = false;
            _entries.Clear();
            _profiles = null;
            RenderList();
            if (_context.Api is null)
                _status.Text = "Offline. Connect to a local Hollow service to load the library.";
            else
                _status.Text = "Connecting to the local library…";
            UpdateEditor();
            UpdateControls();
            if (_context.Api is not null) _ = RefreshAsync();
        }

        public async Task RefreshAsync()
        {
            var api = _context.Api;
            if (_busy || api is null)
            {
                if (api is null) _status.Text = "Offline. Connect to a local Hollow service to load the library.";
                UpdateControls();
                return;
            }
            int version = _version;
            _busy = true;
            _status.Text = "Loading library…";
            UpdateControls();
            try
            {
                var response = await api.SendAsync("GET", CollectionPath);
                if (!Current(version, api)) return;
                if (response is not JsonArray array) throw new InvalidOperationException("Invalid library response.");
                var entries = array.Select(ParseEntry).ToList();
                _entries.Clear();
                _entries.AddRange(entries);
                _profiles = null;
                RenderList();
                try
                {
                    var profileResponse = await api.SendAsync("GET", "/profiles");
                    if (!Current(version, api)) return;
                    if (profileResponse is not JsonArray profiles) throw new InvalidOperationException("Invalid profile response.");
                    _profiles = profiles.Select(ParseProfile).ToList();
                }
                catch (Exception)
                {
                    if (!Current(version, api)) return;
                    _profiles = null;
                }
                _status.Text = _entries.Count == 0
                    ? (_proxy ? "No proxies yet. Profiles without one connect directly." : "No identities yet. Create one to attach to a profile.")
                    : $"{_entries.Count} saved {(_proxy ? "proxies" : "identities")}.";
                if (_profiles is null) _status.Text += " Profile attachments could not be loaded.";
                UpdateEditor();
            }
            catch (Exception ex)
            {
                if (!Current(version, api)) return;
                _profiles = null;
                _status.Text = "Could not load the library. Existing entries may be out of date. " + ErrorSummary(ex) + " Use Refresh to try again.";
                UpdateEditor();
            }
            finally
            {
                if (Current(version, api))
                {
                    _busy = false;
                    UpdateControls();
                }
            }
        }

        private void BuildProxyFields()
        {
            AddText("name", "Name");
            AddChoice("kind", "Kind", new Choice("HTTP CONNECT", "http"), new Choice("SOCKS5", "socks5"));
            AddText("host", "Host");
            AddText("port", "Port");
            var remoteDns = new CheckBox { Content = "Resolve DNS on the SOCKS5 proxy", Margin = new Thickness(0, 4, 0, 10) };
            AutomationProperties.SetName(remoteDns, "Resolve DNS on the SOCKS5 proxy");
            _fields.Add("socks_remote_dns", remoteDns);
            _form.Children.Add(remoteDns);
            remoteDns.Checked += (_, _) => Changed();
            remoteDns.Unchecked += (_, _) => Changed();
            _form.Children.Add(Help("Turning remote DNS off can expose DNS lookups to your local resolver."));
            AddText("username", "Username (write-only)");
            var password = new PasswordBox { Margin = new Thickness(0, 0, 0, 8), MaxWidth = 420, HorizontalAlignment = HorizontalAlignment.Left, MinWidth = 220 };
            _fields.Add("password", password);
            _form.Children.Add(LabelFor("Password (write-only)", password));
            AutomationProperties.SetName(password, "Proxy password, write-only");
            _form.Children.Add(password);
            password.PasswordChanged += (_, _) => Changed();
            var keepCreds = new CheckBox { Content = "Keep existing stored credentials when username and password are blank", Margin = new Thickness(0, 2, 0, 8) };
            AutomationProperties.SetName(keepCreds, "Keep existing stored credentials");
            _fields.Add("preserve_credentials", keepCreds);
            _form.Children.Add(keepCreds);
            keepCreds.Checked += (_, _) => Changed();
            keepCreds.Unchecked += (_, _) => Changed();
            _form.Children.Add(Help("Stored credentials are never echoed back. Leave both fields blank with “Keep existing stored credentials” checked to update other fields without retyping the password."));
            AddText("expected_country", "Expected country (optional)");
            AddText("expected_ip", "Expected egress IP (optional)");
            _form.Children.Add(Help("These are launch-time expectations verified before launching. The service refuses changes while a running profile uses this proxy."));
            _form.Children.Add(Help("TCP reachability checks whether the host and port accept a TCP connection without verifying proxy credentials or egress."));
            ((ComboBox)_fields["kind"]).SelectionChanged += (_, _) =>
            {
                if (_suppress) return;
                UpdateControls();
            };
        }

        private void BuildIdentityFields()
        {
            AddText("timezone", "IANA timezone (for example, Australia/Melbourne)");
            AddText("timezone_offset_minutes", "UTC offset in minutes, east positive");
            AddText("language", "Primary language (for example, en-AU)");
            AddText("languages", "Languages, comma separated");
            AddText("latitude", "Latitude");
            AddText("longitude", "Longitude");
            AddText("accuracy_metres", "Accuracy in metres");
            AddChoice("claimed_os", "Claimed operating system", new Choice("Windows", "windows"), new Choice("macOS", "macos"), new Choice("Linux", "linux"));
            _form.Children.Add(Help("Use decimal points for coordinates. Verify the IANA time zone independently: the service does not fully validate it, and an invalid zone can prevent identity overrides. The offset is stored metadata; the browser derives its actual offset and daylight saving from the time zone."));
            _form.Children.Add(Help("An attached identity can override a profile's timezone, languages and geolocation. Saving an identity may also refresh attached running profiles. Sites may receive the configured location when the browser exposes it."));
            _form.Children.Add(Help("Saving replaces the entire entry; changes made elsewhere after opening this editor may be overwritten."));
        }

        private void AddText(string key, string label)
        {
            var field = new TextBox { Margin = new Thickness(0, 0, 0, 8), MaxWidth = 420, MinWidth = 220, HorizontalAlignment = HorizontalAlignment.Left };
            _fields.Add(key, field);
            _form.Children.Add(LabelFor(label, field));
            AutomationProperties.SetName(field, label);
            _form.Children.Add(field);
            field.TextChanged += (_, _) => Changed();
        }

        private void AddChoice(string key, string label, params Choice[] choices)
        {
            var field = new ComboBox { Margin = new Thickness(0, 0, 0, 8), MinWidth = 220, HorizontalAlignment = HorizontalAlignment.Left };
            foreach (var choice in choices) field.Items.Add(choice);
            _fields.Add(key, field);
            _form.Children.Add(LabelFor(label, field));
            AutomationProperties.SetName(field, label);
            _form.Children.Add(field);
            field.SelectionChanged += (_, _) => Changed();
        }

        private void Changed()
        {
            if (!_suppress && _hasDraft)
            {
                _dirty = true;
                _formMessage.Text = "Unsaved changes.";
            }
        }

        private void NewDraft()
        {
            if (!CanLeaveDraft()) return;
            _suppress = true;
            try
            {
                _hasDraft = true;
                _activeId = null;
                _hadCredentials = false;
                _draftVersion = _version;
                _list.SelectedItem = null;
                ClearFields();
                if (_proxy) { SetChoice("kind", "http"); ((CheckBox)_fields["socks_remote_dns"]).IsChecked = true; }
                else
                {
                    SetText("timezone_offset_minutes", "0");
                    SetText("accuracy_metres", "100");
                    SetChoice("claimed_os", "windows");
                }
                _dirty = true;
                _formMessage.Text = "New unsaved draft.";
            }
            finally { _suppress = false; }
            UpdateEditor();
            UpdateControls();
        }

        private void SelectionChanged()
        {
            if (_suppress || _list.SelectedItem is not Entry entry || (entry.Id == _activeId && DraftIsCurrent)) return;
            if (!CanLeaveDraft())
            {
                RenderList();
                return;
            }
            OpenEntry(entry);
        }

        private void OpenEntry(Entry entry)
        {
            _suppress = true;
            try
            {
                _hasDraft = true;
                _activeId = entry.Id;
                _draftVersion = _version;
                ClearFields();
                var obj = entry.Data;
                if (_proxy)
                {
                    SetText("name", RequiredString(obj, "name"));
                    SetChoice("kind", RequiredString(obj, "kind"));
                    SetText("host", RequiredString(obj, "host"));
                    SetText("port", RequiredInt(obj, "port").ToString(CultureInfo.InvariantCulture));
                    ((CheckBox)_fields["socks_remote_dns"]).IsChecked = RequiredString(obj, "kind") == "socks5" ? RequiredBool(obj, "socks_remote_dns") : true;
                    SetText("expected_country", OptionalString(obj, "expected_country") ?? "");
                    SetText("expected_ip", OptionalString(obj, "expected_ip") ?? "");
                    _hadCredentials = RequiredBool(obj, "has_credentials");
                    ((CheckBox)_fields["preserve_credentials"]).IsChecked = _hadCredentials;
                    // Never populate either credential from a response, even if an unexpected key exists.
                }
                else
                {
                    SetText("timezone", RequiredString(obj, "timezone"));
                    SetText("timezone_offset_minutes", RequiredInt(obj, "timezone_offset_minutes").ToString(CultureInfo.InvariantCulture));
                    SetText("language", RequiredString(obj, "language"));
                    SetText("languages", string.Join(", ", RequiredLanguages(obj)));
                    SetText("latitude", RequiredDouble(obj, "latitude").ToString("R", CultureInfo.InvariantCulture));
                    SetText("longitude", RequiredDouble(obj, "longitude").ToString("R", CultureInfo.InvariantCulture));
                    SetText("accuracy_metres", RequiredUInt(obj, "accuracy_metres").ToString(CultureInfo.InvariantCulture));
                    SetChoice("claimed_os", RequiredString(obj, "claimed_os"));
                    _hadCredentials = false;
                }
                _dirty = false;
                _formMessage.Text = "";
            }
            finally { _suppress = false; }
            UpdateEditor();
            UpdateControls();
        }

        private void CloseDraft()
        {
            if (!CanLeaveDraft()) return;
            _suppress = true;
            try
            {
                _hasDraft = false;
                _activeId = null;
                _dirty = false;
                _hadCredentials = false;
                ClearFields();
                _list.SelectedItem = null;
                _formMessage.Text = "";
            }
            finally { _suppress = false; }
            UpdateEditor();
            UpdateControls();
        }

        private bool CanLeaveDraft()
        {
            if (!_hasDraft || !_dirty) return true;
            return MessageBox.Show("Discard the unsaved changes in this editor?", "Discard changes?", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No) == MessageBoxResult.Yes;
        }

        private async Task SaveAsync()
        {
            var api = _context.Api;
            if (_busy || api is null || !DraftIsCurrent) return;
            JsonObject body;
            try { body = _proxy ? ProxyBody() : IdentityBody(); }
            catch (ArgumentException ex) { _formMessage.Text = ex.Message; return; }

            bool preserveCreds = _proxy && _fields.TryGetValue("preserve_credentials", out var keepBox) && ((CheckBox)keepBox).IsChecked == true;
            if (_proxy && _activeId is not null && _hadCredentials && !preserveCreds && body["password"] is null &&
                MessageBox.Show("You unchecked “Keep existing stored credentials” with blank fields. Saving will permanently remove the proxy's stored credentials. Continue?", "Clear stored credentials?", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No) != MessageBoxResult.Yes)
                return;

            int version = _version;
            string? id = _activeId;
            _busy = true;
            _formMessage.Text = "Saving…";
            UpdateControls();
            try
            {
                var result = await api.SendAsync(id is null ? "POST" : "PUT", id is null ? CollectionPath : ItemPath(id), body);
                if (!Current(version, api)) return;
                // Parse the returned record before treating it as a usable saved editor.
                Entry saved;
                try { saved = ParseEntry(result); }
                catch (Exception)
                {
                    _formMessage.Text = "The service accepted the save, but its reply could not be read. Your input is kept. Refresh and check the library before retrying.";
                    return;
                }
                _entries.RemoveAll(item => item.Id == saved.Id);
                _entries.Add(saved);
                OpenEntry(saved); // Clears the entered password only after a successful save.
                RenderList();
                _formMessage.Text = "Saved. Refresh to check profile attachments.";
                _context.Report(_proxy ? "Proxy saved." : "Identity saved.");
            }
            catch (Exception ex)
            {
                if (!Current(version, api)) return;
                _formMessage.Text = "Save did not complete. " + ErrorSummary(ex) + " Your input is kept. If the connection failed, refresh and check before retrying; the service may have received the request.";
                _context.Report("Could not confirm the save; input was kept.", true);
            }
            finally
            {
                if (Current(version, api))
                {
                    _busy = false;
                    UpdateControls();
                }
            }
        }

        private JsonObject ProxyBody()
        {
            string name = Text("name").Trim();
            string host = Text("host").Trim();
            string user = Text("username");
            string password = ((PasswordBox)_fields["password"]).Password;
            string kind = Selected("kind");
            if (name.Length == 0) throw new ArgumentException("A proxy name is required.");
            if (kind is not ("http" or "socks5")) throw new ArgumentException("Select HTTP CONNECT or SOCKS5.");
            if (host.Length == 0 || host.Any(c => char.IsWhiteSpace(c) || char.IsControl(c))) throw new ArgumentException("Host is required and cannot contain whitespace or control characters.");
            if (!int.TryParse(Text("port").Trim(), NumberStyles.None, CultureInfo.InvariantCulture, out int port) || port is < 1 or > 65535) throw new ArgumentException("Port must be between 1 and 65535.");
            if ((user.Length == 0) != (password.Length == 0)) throw new ArgumentException("Enter both a username and password, or leave both empty.");
            bool preserve = _activeId is not null && _hadCredentials && user.Length == 0 && password.Length == 0
                && ((CheckBox)_fields["preserve_credentials"]).IsChecked == true;
            return new JsonObject
            {
                ["name"] = name, ["kind"] = kind, ["host"] = host, ["port"] = port,
                ["username"] = user.Length == 0 ? null : user,
                ["password"] = password.Length == 0 ? null : password,
                ["socks_remote_dns"] = kind == "socks5" && ((CheckBox)_fields["socks_remote_dns"]).IsChecked == true,
                ["expected_country"] = NullIfEmpty(Text("expected_country")),
                ["expected_ip"] = NullIfEmpty(Text("expected_ip")),
                ["preserve_credentials"] = preserve
            };
        }

        private static bool IsPlausibleIanaTimezone(string tz)
        {
            if (TimeZoneInfo.TryConvertIanaIdToWindowsId(tz, out _)) return true;
            if (string.Equals(tz, "UTC", StringComparison.OrdinalIgnoreCase) || string.Equals(tz, "Etc/UTC", StringComparison.OrdinalIgnoreCase)) return true;
            var parts = tz.Split('/');
            return parts.Length is >= 2 and <= 3
                && parts.All(p => p.Length > 0 && p.All(c => char.IsLetterOrDigit(c) || c is '_' or '-' or '+' or '.'));
        }

        private JsonObject IdentityBody()
        {
            string timezone = Text("timezone").Trim();
            string language = Text("language").Trim();
            if (timezone.Length == 0 || timezone.Any(char.IsWhiteSpace)) throw new ArgumentException("Enter a timezone without whitespace.");
            if (!IsPlausibleIanaTimezone(timezone)) throw new ArgumentException("Enter a valid IANA timezone such as America/New_York, Europe/London, or UTC.");
            if (Selected("claimed_os") is not ("windows" or "macos" or "linux")) throw new ArgumentException("Select a claimed operating system.");
            if (language.Length == 0 || InvalidLanguage(language)) throw new ArgumentException("Enter a primary language without control characters.");
            if (!int.TryParse(Text("timezone_offset_minutes").Trim(), NumberStyles.Integer, CultureInfo.InvariantCulture, out int offset) || offset is < -840 or > 840) throw new ArgumentException("UTC offset must be an integer from -840 to 840 minutes.");
            if (!double.TryParse(Text("latitude").Trim(), NumberStyles.Float, CultureInfo.InvariantCulture, out double latitude) || !double.IsFinite(latitude) || latitude is < -90 or > 90) throw new ArgumentException("Latitude must be a finite number from -90 to 90.");
            if (!double.TryParse(Text("longitude").Trim(), NumberStyles.Float, CultureInfo.InvariantCulture, out double longitude) || !double.IsFinite(longitude) || longitude is < -180 or > 180) throw new ArgumentException("Longitude must be a finite number from -180 to 180.");
            if (!uint.TryParse(Text("accuracy_metres").Trim(), NumberStyles.None, CultureInfo.InvariantCulture, out uint accuracy)) throw new ArgumentException("Accuracy must be a non-negative whole number.");
            var languages = Text("languages").Split(',').Select(s => s.Trim()).Where(s => s.Length > 0).ToList();
            if (languages.Any(InvalidLanguage)) throw new ArgumentException("Languages cannot contain control characters.");
            if (languages.Count == 0) languages.Add(language);
            if (!string.Equals(languages[0], language, StringComparison.OrdinalIgnoreCase)) throw new ArgumentException("The first language must match the primary language; it controls the browser locale.");
            var languageArray = new JsonArray();
            foreach (string item in languages) languageArray.Add(item);
            return new JsonObject
            {
                ["timezone"] = timezone, ["timezone_offset_minutes"] = offset, ["language"] = language,
                ["languages"] = languageArray, ["latitude"] = latitude, ["longitude"] = longitude,
                ["accuracy_metres"] = accuracy, ["claimed_os"] = Selected("claimed_os")
            };
        }

        private async Task DeleteAsync()
        {
            var api = _context.Api;
            string? id = _activeId;
            if (_busy || api is null || id is null || !DraftIsCurrent) return;
            string attachmentNote = AttachmentNote(id);
            string warning = $"Delete this {Singular}? This cannot be undone.\n\n{attachmentNote}\n\nThe server refuses deletion while profiles reference it.";
            if (_proxy && _hadCredentials) warning += " Stored credentials will also be permanently removed.";
            if (_dirty) warning += " Unsaved editor changes will also be discarded if deletion succeeds.";
            if (MessageBox.Show(warning, $"Delete {Singular}?", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No) != MessageBoxResult.Yes) return;

            int version = _version;
            _busy = true;
            _formMessage.Text = "Deleting…";
            UpdateControls();
            try
            {
                await api.SendAsync("DELETE", ItemPath(id));
                if (!Current(version, api)) return;
                _entries.RemoveAll(item => item.Id == id);
                _dirty = false;
                CloseDraft();
                RenderList();
                _status.Text = $"{(_proxy ? "Proxy" : "Identity")} deleted. Profile references can be refreshed.";
                _context.Report(_proxy ? "Proxy deleted." : "Identity deleted.");
            }
            catch (Exception ex)
            {
                if (!Current(version, api)) return;
                _formMessage.Text = "Deletion could not be confirmed. " + ErrorSummary(ex) + " The entry may be referenced or in use. Your input is kept; refresh to check its current state.";
                _context.Report("Could not confirm deletion.", true);
            }
            finally
            {
                if (Current(version, api))
                {
                    _busy = false;
                    UpdateControls();
                }
            }
        }

        private async Task TestTcpAsync()
        {
            if (!_proxy || _busy || !_hasDraft) return;
            string host = Text("host").Trim();
            if (host.Length == 0 || host.Any(c => char.IsWhiteSpace(c) || char.IsControl(c)) ||
                !int.TryParse(Text("port").Trim(), NumberStyles.None, CultureInfo.InvariantCulture, out int port) || port is < 1 or > 65535)
            {
                _formMessage.Text = "Enter a valid host and port before testing TCP.";
                return;
            }
            int version = _version;
            _busy = true;
            _formMessage.Text = $"Testing TCP reachability to {host}:{port}…";
            UpdateControls();
            try
            {
                using var client = new TcpClient();
                using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
                var watch = Stopwatch.StartNew();
                await client.ConnectAsync(host, port, timeout.Token);
                if (_version != version) return;
                _formMessage.Text = $"TCP connection opened in {watch.ElapsedMilliseconds} ms (reachability only; credentials and egress are verified at launch).";
            }
            catch (Exception)
            {
                if (_version != version) return;
                _formMessage.Text = "TCP connection could not be opened or timed out.";
            }
            finally
            {
                if (_version == version)
                {
                    _busy = false;
                    UpdateControls();
                }
            }
        }

        private Entry ParseEntry(JsonNode? node)
        {
            if (node is not JsonObject obj) throw new InvalidOperationException("Invalid library entry.");
            string id = RequiredString(obj, "id");
            if (string.IsNullOrWhiteSpace(id)) throw new InvalidOperationException("Missing library ID.");
            if (_proxy)
            {
                string name = RequiredString(obj, "name");
                string kind = RequiredString(obj, "kind");
                if (kind is not ("http" or "socks5" or "wire_guard")) throw new InvalidOperationException("Unknown proxy kind.");
                string host = RequiredString(obj, "host");
                int port = RequiredInt(obj, "port");
                if (port is < 1 or > 65535) throw new InvalidOperationException("Invalid proxy port.");
                _ = RequiredBool(obj, "socks_remote_dns");
                bool hasCredentials = RequiredBool(obj, "has_credentials");
                _ = OptionalString(obj, "expected_country");
                _ = OptionalString(obj, "expected_ip");
                string kindLabel = kind switch { "http" => "HTTP CONNECT", "socks5" => "SOCKS5", _ => "WireGuard" };
                var safeFields = CopyFields(obj, "id", "name", "kind", "host", "port", "socks_remote_dns", "expected_country", "expected_ip", "has_credentials");
                return new Entry(id, $"{name}\n{kindLabel} · {host}:{port}\n{(hasCredentials ? "Credentials stored" : "No credentials")}", $"{name} {kindLabel} {host}", safeFields);
            }
            string timezone = RequiredString(obj, "timezone");
            string language = RequiredString(obj, "language");
            _ = RequiredInt(obj, "timezone_offset_minutes");
            var languages = RequiredLanguages(obj);
            _ = RequiredDouble(obj, "latitude");
            _ = RequiredDouble(obj, "longitude");
            _ = RequiredUInt(obj, "accuracy_metres");
            string os = RequiredString(obj, "claimed_os");
            if (os is not ("windows" or "macos" or "linux")) throw new InvalidOperationException("Unknown claimed OS.");
            var identityFields = CopyFields(obj, "id", "timezone", "timezone_offset_minutes", "language", "languages", "latitude", "longitude", "accuracy_metres", "claimed_os");
            return new Entry(id, $"{timezone}\n{language} · {os}", $"{timezone} {language} {os} {string.Join(" ", languages)}", identityFields);
        }

        private static ProfileReference ParseProfile(JsonNode? node)
        {
            if (node is not JsonObject obj) throw new InvalidOperationException("Invalid profile response.");
            return new ProfileReference(RequiredString(obj, "name"), OptionalString(obj, "proxy_id"), OptionalString(obj, "identity_id"));
        }

        private void RenderList()
        {
            string query = _search.Text.Trim();
            var visible = _entries.Where(item => item.Search.Contains(query, StringComparison.OrdinalIgnoreCase)).ToList();
            _filterNote.Text = query.Length > 0 && _entries.Count > 0 && visible.Count == 0 ? "No entries match this filter." : "";
            _suppress = true;
            try
            {
                _list.Items.Clear();
                foreach (var item in visible)
                {
                    _list.Items.Add(item);
                    if (_hasDraft && _draftVersion == _version && item.Id == _activeId) _list.SelectedItem = item;
                }
            }
            finally { _suppress = false; }
        }

        private void UpdateEditor()
        {
            if (!_hasDraft)
            {
                _editorHeading.Text = _proxy ? "Select or add a proxy" : "Select or add an identity";
                _editorNote.Text = _context.Api is null ? "The local service is offline." : "Choose an entry from the library or create a new one.";
                return;
            }
            _editorHeading.Text = _activeId is null ? $"New {Singular}" : $"Edit {Singular}";
            if (!DraftIsCurrent)
                _editorNote.Text = "This draft belongs to a previous connection. Its input is preserved, but it cannot be saved to this workspace. Copy any needed values, then close or select an entry from the current library.";
            else if (_activeId is not null)
                _editorNote.Text = AttachmentNote(_activeId) + (_proxy && _hadCredentials ? " Credentials are stored but cannot be displayed; re-enter both to keep them when saving." : "");
            else
                _editorNote.Text = "This is a local draft until saved successfully.";
        }

        private string AttachmentNote(string id)
        {
            if (_profiles is null) return "Profile attachments are unavailable; they may have changed.";
            var names = _profiles.Where(p => (_proxy ? p.ProxyId : p.IdentityId) == id).Select(p => p.Name).ToList();
            return names.Count == 0 ? "No attached profiles were found at the last refresh; attachments may have changed." : $"Attached at the last refresh: {string.Join(", ", names)}. Attachments may have changed.";
        }

        private void UpdateControls()
        {
            bool connected = _context.Api is not null;
            _newButton.IsEnabled = connected && !_busy;
            _refreshButton.IsEnabled = connected && !_busy;
            _list.IsEnabled = !_busy;
            _search.IsEnabled = !_busy;
            foreach (var field in _fields.Values) field.IsEnabled = _hasDraft && !_busy;
            if (_proxy && _fields.TryGetValue("socks_remote_dns", out var dns)) dns.IsEnabled = _hasDraft && !_busy && Selected("kind") == "socks5";
            if (_proxy && _fields.TryGetValue("preserve_credentials", out var keep)) keep.IsEnabled = _hasDraft && !_busy && _activeId is not null && _hadCredentials;
            _saveButton.IsEnabled = connected && DraftIsCurrent && !_busy;
            _deleteButton.IsEnabled = connected && DraftIsCurrent && _activeId is not null && !_busy;
            _cancelButton.IsEnabled = _hasDraft && !_busy;
            _testButton.IsEnabled = _hasDraft && !_busy;
        }

        private void ClearFields()
        {
            foreach (var field in _fields.Values)
            {
                if (field is TextBox text) text.Text = "";
                else if (field is PasswordBox password) password.Clear();
                else if (field is CheckBox check) check.IsChecked = false;
                else if (field is ComboBox combo) combo.SelectedIndex = -1;
            }
        }

        private string Text(string key) => ((TextBox)_fields[key]).Text;
        private void SetText(string key, string value) => ((TextBox)_fields[key]).Text = value;
        private string Selected(string key) => ((ComboBox)_fields[key]).SelectedItem is Choice choice ? choice.Value : "";
        private void SetChoice(string key, string value)
        {
            var combo = (ComboBox)_fields[key];
            combo.SelectedItem = combo.Items.OfType<Choice>().FirstOrDefault(choice => choice.Value == value);
        }
        private string ItemPath(string id) => CollectionPath + "/" + Uri.EscapeDataString(id);
        private bool Current(int version, HollowApiClient api) => version == _version && ReferenceEquals(api, _context.Api);
        private static string? NullIfEmpty(string value) => string.IsNullOrWhiteSpace(value) ? null : value.Trim();
        private static bool InvalidLanguage(string value) => value.IndexOfAny(new[] { '\r', '\n', '\0' }) >= 0;
        private static string ErrorSummary(Exception ex) => ex is HollowApiException { StatusCode: int status } ? $"Local service returned HTTP {status}." : "The local service did not return a usable response.";
        private static JsonObject CopyFields(JsonObject source, params string[] keys)
        {
            var result = new JsonObject();
            foreach (string key in keys) result[key] = source[key]?.DeepClone();
            return result;
        }
        private static string RequiredString(JsonObject obj, string key) => obj[key]?.GetValue<string>() ?? throw new InvalidOperationException($"Missing {key}.");
        private static string? OptionalString(JsonObject obj, string key) => obj[key] is null ? null : obj[key]!.GetValue<string>();
        private static int RequiredInt(JsonObject obj, string key) => obj[key]?.GetValue<int>() ?? throw new InvalidOperationException($"Missing {key}.");
        private static uint RequiredUInt(JsonObject obj, string key) => obj[key]?.GetValue<uint>() ?? throw new InvalidOperationException($"Missing {key}.");
        private static double RequiredDouble(JsonObject obj, string key)
        {
            double value = obj[key]?.GetValue<double>() ?? throw new InvalidOperationException($"Missing {key}.");
            return double.IsFinite(value) ? value : throw new InvalidOperationException($"Invalid {key}.");
        }
        private static bool RequiredBool(JsonObject obj, string key) => obj[key]?.GetValue<bool>() ?? throw new InvalidOperationException($"Missing {key}.");
        private static List<string> RequiredLanguages(JsonObject obj)
        {
            if (obj["languages"] is not JsonArray array) throw new InvalidOperationException("Missing languages.");
            return array.Select(item => item?.GetValue<string>() ?? throw new InvalidOperationException("Invalid language.")).ToList();
        }

        private static TextBlock Message() => new() { TextWrapping = TextWrapping.Wrap };
        private static TextBlock Heading(string value) => new() { Text = value, FontSize = 18, FontWeight = FontWeights.SemiBold, TextWrapping = TextWrapping.Wrap };
        private static TextBlock Help(string value) => new() { Text = value, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 2, 0, 10), MaxWidth = 650, HorizontalAlignment = HorizontalAlignment.Left };
        private static Label LabelFor(string label, Control target) => new() { Content = label, Target = target, Padding = new Thickness(0, 2, 0, 2) };
        private static Button Button(string label) => new() { Content = label, Margin = new Thickness(0, 0, 8, 8), Padding = new Thickness(10, 5, 10, 5), MinWidth = 70 };
        private sealed record Choice(string Label, string Value) { public override string ToString() => Label; }
        private sealed record Entry(string Id, string Display, string Search, JsonObject Data) { public override string ToString() => Display; }
        private sealed record ProfileReference(string Name, string? ProxyId, string? IdentityId);
    }
}
