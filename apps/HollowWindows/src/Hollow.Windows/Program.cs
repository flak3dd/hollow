using System.Collections.Concurrent;
using System.IO;
using System.Net.Http;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Media;
using Hollow.Core;
using Hollow.Windows.Views;
using Microsoft.Win32;

namespace Hollow.Windows;

public static class Program
{
    private static readonly ConcurrentDictionary<string, SolidColorBrush> BrushCache = new(StringComparer.OrdinalIgnoreCase);

    [STAThread]
    public static void Main()
    {
        var app = new Application();
        ConfigureStyles(app.Resources);
        app.Run(new MainWindow());
    }

    private static void ConfigureStyles(ResourceDictionary resources)
    {
        // The accent and page colour come from the shared design tokens
        // (design/tokens.json, generated into Hollow.Core/DesignTokens.cs).
        const string darkThemeXaml = $$$"""
<ResourceDictionary xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
                    xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
    <SolidColorBrush x:Key="BgBase" Color="{{{DesignTokens.Dark.BgDeep}}}" />
    <SolidColorBrush x:Key="BgPanel" Color="#111725" />
    <SolidColorBrush x:Key="BgSurface" Color="#192032" />
    <SolidColorBrush x:Key="BgHover" Color="#242E49" />
    <SolidColorBrush x:Key="BgPressed" Color="#314066" />
    <SolidColorBrush x:Key="BgDisabled" Color="#141926" />
    <SolidColorBrush x:Key="BorderSubtle" Color="#2E3852" />
    <SolidColorBrush x:Key="BorderStrong" Color="#445275" />
    <SolidColorBrush x:Key="AccentBrush" Color="{{{DesignTokens.Dark.Accent}}}" />
    <SolidColorBrush x:Key="AccentSoft" Color="#252E52" />
    <SolidColorBrush x:Key="InkPrimary" Color="#EDF0FF" />
    <SolidColorBrush x:Key="InkMuted" Color="#AEB8D6" />
    <SolidColorBrush x:Key="InkDisabled" Color="#657091" />

    <SolidColorBrush x:Key="{x:Static SystemColors.WindowBrushKey}" Color="#192032" />
    <SolidColorBrush x:Key="{x:Static SystemColors.WindowTextBrushKey}" Color="#EDF0FF" />
    <SolidColorBrush x:Key="{x:Static SystemColors.ControlBrushKey}" Color="#192032" />
    <SolidColorBrush x:Key="{x:Static SystemColors.ControlTextBrushKey}" Color="#EDF0FF" />
    <SolidColorBrush x:Key="{x:Static SystemColors.HighlightBrushKey}" Color="#354473" />
    <SolidColorBrush x:Key="{x:Static SystemColors.HighlightTextBrushKey}" Color="#FFFFFF" />
    <SolidColorBrush x:Key="{x:Static SystemColors.InactiveSelectionHighlightBrushKey}" Color="#273252" />
    <SolidColorBrush x:Key="{x:Static SystemColors.InactiveSelectionHighlightTextBrushKey}" Color="#EDF0FF" />
    <SolidColorBrush x:Key="{x:Static SystemColors.GrayTextBrushKey}" Color="#657091" />
    <SolidColorBrush x:Key="{x:Static SystemColors.ActiveBorderBrushKey}" Color="#394461" />

    <Style TargetType="{x:Type TextBlock}">
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="TextWrapping" Value="Wrap" />
    </Style>

    <Style TargetType="{x:Type Label}">
        <Setter Property="Foreground" Value="{StaticResource InkMuted}" />
        <Setter Property="FontWeight" Value="SemiBold" />
    </Style>

    <Style TargetType="{x:Type ToolTip}">
        <Setter Property="Background" Value="#141B2D" />
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="BorderBrush" Value="{StaticResource BorderStrong}" />
        <Setter Property="BorderThickness" Value="1" />
        <Setter Property="Padding" Value="8,5" />
    </Style>

    <Style TargetType="{x:Type Button}">
        <Setter Property="Background" Value="#253050" />
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="BorderBrush" Value="{StaticResource BorderStrong}" />
        <Setter Property="BorderThickness" Value="1" />
        <Setter Property="Padding" Value="12,7" />
        <Setter Property="Margin" Value="0,3,8,3" />
        <Setter Property="FontSize" Value="13" />
        <Setter Property="Cursor" Value="Hand" />
        <Setter Property="Template">
            <Setter.Value>
                <ControlTemplate TargetType="{x:Type Button}">
                    <Border x:Name="Chrome"
                            Background="{TemplateBinding Background}"
                            BorderBrush="{TemplateBinding BorderBrush}"
                            BorderThickness="{TemplateBinding BorderThickness}"
                            CornerRadius="6"
                            Padding="{TemplateBinding Padding}">
                        <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center" RecognizesAccessKey="True" />
                    </Border>
                    <ControlTemplate.Triggers>
                        <Trigger Property="IsMouseOver" Value="True">
                            <Setter TargetName="Chrome" Property="Background" Value="#31406A" />
                            <Setter TargetName="Chrome" Property="BorderBrush" Value="{StaticResource AccentBrush}" />
                        </Trigger>
                        <Trigger Property="IsPressed" Value="True">
                            <Setter TargetName="Chrome" Property="Background" Value="#3C4E80" />
                        </Trigger>
                        <Trigger Property="IsEnabled" Value="False">
                            <Setter TargetName="Chrome" Property="Background" Value="{StaticResource BgDisabled}" />
                            <Setter TargetName="Chrome" Property="BorderBrush" Value="#232B40" />
                            <Setter Property="Foreground" Value="{StaticResource InkDisabled}" />
                        </Trigger>
                    </ControlTemplate.Triggers>
                </ControlTemplate>
            </Setter.Value>
        </Setter>
    </Style>

    <Style TargetType="{x:Type TextBox}">
        <Setter Property="Background" Value="{StaticResource BgSurface}" />
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="BorderBrush" Value="{StaticResource BorderSubtle}" />
        <Setter Property="BorderThickness" Value="1" />
        <Setter Property="Padding" Value="8,6" />
        <Setter Property="Margin" Value="0,4,0,8" />
        <Setter Property="CaretBrush" Value="#FFFFFF" />
        <Setter Property="SelectionBrush" Value="{StaticResource AccentBrush}" />
        <Style.Triggers>
            <Trigger Property="IsKeyboardFocused" Value="True">
                <Setter Property="BorderBrush" Value="{StaticResource AccentBrush}" />
            </Trigger>
            <Trigger Property="IsEnabled" Value="False">
                <Setter Property="Background" Value="{StaticResource BgDisabled}" />
                <Setter Property="Foreground" Value="{StaticResource InkDisabled}" />
            </Trigger>
        </Style.Triggers>
    </Style>

    <Style TargetType="{x:Type PasswordBox}">
        <Setter Property="Background" Value="{StaticResource BgSurface}" />
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="BorderBrush" Value="{StaticResource BorderSubtle}" />
        <Setter Property="BorderThickness" Value="1" />
        <Setter Property="Padding" Value="8,6" />
        <Setter Property="Margin" Value="0,4,0,8" />
        <Setter Property="CaretBrush" Value="#FFFFFF" />
        <Setter Property="SelectionBrush" Value="{StaticResource AccentBrush}" />
        <Style.Triggers>
            <Trigger Property="IsKeyboardFocused" Value="True">
                <Setter Property="BorderBrush" Value="{StaticResource AccentBrush}" />
            </Trigger>
            <Trigger Property="IsEnabled" Value="False">
                <Setter Property="Background" Value="{StaticResource BgDisabled}" />
                <Setter Property="Foreground" Value="{StaticResource InkDisabled}" />
            </Trigger>
        </Style.Triggers>
    </Style>

    <Style TargetType="{x:Type CheckBox}">
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="Margin" Value="0,4,0,4" />
        <Style.Triggers>
            <Trigger Property="IsEnabled" Value="False">
                <Setter Property="Foreground" Value="{StaticResource InkDisabled}" />
            </Trigger>
        </Style.Triggers>
    </Style>

    <Style TargetType="{x:Type ComboBoxItem}">
        <Setter Property="Background" Value="{StaticResource BgSurface}" />
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="Padding" Value="10,6" />
        <Setter Property="Template">
            <Setter.Value>
                <ControlTemplate TargetType="{x:Type ComboBoxItem}">
                    <Border x:Name="Bd" Background="{TemplateBinding Background}" Padding="{TemplateBinding Padding}">
                        <ContentPresenter />
                    </Border>
                    <ControlTemplate.Triggers>
                        <Trigger Property="IsHighlighted" Value="True">
                            <Setter TargetName="Bd" Property="Background" Value="#31406A" />
                            <Setter Property="Foreground" Value="#FFFFFF" />
                        </Trigger>
                        <Trigger Property="IsSelected" Value="True">
                            <Setter TargetName="Bd" Property="Background" Value="{StaticResource AccentSoft}" />
                        </Trigger>
                    </ControlTemplate.Triggers>
                </ControlTemplate>
            </Setter.Value>
        </Setter>
    </Style>

    <Style TargetType="{x:Type ComboBox}">
        <Setter Property="Background" Value="{StaticResource BgSurface}" />
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="BorderBrush" Value="{StaticResource BorderSubtle}" />
        <Setter Property="BorderThickness" Value="1" />
        <Setter Property="Padding" Value="8,6" />
        <Setter Property="Margin" Value="0,4,0,8" />
        <Setter Property="Template">
            <Setter.Value>
                <ControlTemplate TargetType="{x:Type ComboBox}">
                    <Grid>
                        <ToggleButton x:Name="ToggleButton"
                                      Focusable="False"
                                      ClickMode="Press"
                                      IsChecked="{Binding IsDropDownOpen, Mode=TwoWay, RelativeSource={RelativeSource TemplatedParent}}">
                            <ToggleButton.Template>
                                <ControlTemplate TargetType="{x:Type ToggleButton}">
                                    <Border x:Name="Border"
                                            Background="{StaticResource BgSurface}"
                                            BorderBrush="{StaticResource BorderSubtle}"
                                            BorderThickness="1"
                                            CornerRadius="5">
                                        <Grid>
                                            <Grid.ColumnDefinitions>
                                                <ColumnDefinition Width="*" />
                                                <ColumnDefinition Width="26" />
                                            </Grid.ColumnDefinitions>
                                            <Path Grid.Column="1"
                                                  HorizontalAlignment="Center"
                                                  VerticalAlignment="Center"
                                                  Fill="{StaticResource InkMuted}"
                                                  Data="M 0 0 L 4 4 L 8 0 Z" />
                                        </Grid>
                                    </Border>
                                    <ControlTemplate.Triggers>
                                        <Trigger Property="IsMouseOver" Value="True">
                                            <Setter TargetName="Border" Property="BorderBrush" Value="{StaticResource AccentBrush}" />
                                        </Trigger>
                                        <Trigger Property="IsEnabled" Value="False">
                                            <Setter TargetName="Border" Property="Background" Value="{StaticResource BgDisabled}" />
                                        </Trigger>
                                    </ControlTemplate.Triggers>
                                </ControlTemplate>
                            </ToggleButton.Template>
                        </ToggleButton>
                        <ContentPresenter x:Name="ContentSite"
                                          IsHitTestVisible="False"
                                          Content="{TemplateBinding SelectionBoxItem}"
                                          ContentTemplate="{TemplateBinding SelectionBoxItemTemplate}"
                                          Margin="10,6,28,6"
                                          VerticalAlignment="Center"
                                          HorizontalAlignment="Left" />
                        <Popup x:Name="Popup"
                               Placement="Bottom"
                               IsOpen="{TemplateBinding IsDropDownOpen}"
                               AllowsTransparency="True"
                               Focusable="False"
                               PopupAnimation="Fade">
                            <Grid MinWidth="{TemplateBinding ActualWidth}" MaxHeight="{TemplateBinding MaxDropDownHeight}">
                                <Border Background="{StaticResource BgSurface}"
                                        BorderBrush="{StaticResource BorderStrong}"
                                        BorderThickness="1"
                                        CornerRadius="5">
                                    <ScrollViewer Margin="2" SnapsToDevicePixels="True">
                                        <StackPanel IsItemsHost="True" KeyboardNavigation.DirectionalNavigation="Contained" />
                                    </ScrollViewer>
                                </Border>
                            </Grid>
                        </Popup>
                    </Grid>
                    <ControlTemplate.Triggers>
                        <Trigger Property="IsEnabled" Value="False">
                            <Setter Property="Foreground" Value="{StaticResource InkDisabled}" />
                        </Trigger>
                    </ControlTemplate.Triggers>
                </ControlTemplate>
            </Setter.Value>
        </Setter>
    </Style>

    <Style TargetType="{x:Type ListBox}">
        <Setter Property="Background" Value="{StaticResource BgPanel}" />
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="BorderBrush" Value="{StaticResource BorderSubtle}" />
        <Setter Property="BorderThickness" Value="1" />
        <Setter Property="Padding" Value="4" />
    </Style>

    <Style TargetType="{x:Type ListBoxItem}">
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="Padding" Value="10,8" />
        <Setter Property="Margin" Value="0,1" />
        <Setter Property="Template">
            <Setter.Value>
                <ControlTemplate TargetType="{x:Type ListBoxItem}">
                    <Border x:Name="Bd" Background="Transparent" CornerRadius="6" Padding="{TemplateBinding Padding}">
                        <ContentPresenter />
                    </Border>
                    <ControlTemplate.Triggers>
                        <Trigger Property="IsMouseOver" Value="True">
                            <Setter TargetName="Bd" Property="Background" Value="#1E2740" />
                        </Trigger>
                        <Trigger Property="IsSelected" Value="True">
                            <Setter TargetName="Bd" Property="Background" Value="#2A365C" />
                            <Setter Property="Foreground" Value="#FFFFFF" />
                        </Trigger>
                    </ControlTemplate.Triggers>
                </ControlTemplate>
            </Setter.Value>
        </Setter>
    </Style>

    <Style TargetType="{x:Type ListView}">
        <Setter Property="Background" Value="{StaticResource BgPanel}" />
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="BorderBrush" Value="{StaticResource BorderSubtle}" />
        <Setter Property="BorderThickness" Value="1" />
    </Style>

    <Style TargetType="{x:Type ListViewItem}">
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="Background" Value="Transparent" />
        <Setter Property="Padding" Value="6,4" />
        <Style.Triggers>
            <Trigger Property="IsMouseOver" Value="True">
                <Setter Property="Background" Value="#1E2740" />
            </Trigger>
            <Trigger Property="IsSelected" Value="True">
                <Setter Property="Background" Value="#2A365C" />
                <Setter Property="Foreground" Value="#FFFFFF" />
            </Trigger>
        </Style.Triggers>
    </Style>

    <Style TargetType="{x:Type GridViewColumnHeader}">
        <Setter Property="Background" Value="#161E31" />
        <Setter Property="Foreground" Value="{StaticResource InkMuted}" />
        <Setter Property="BorderBrush" Value="{StaticResource BorderSubtle}" />
        <Setter Property="BorderThickness" Value="0,0,1,1" />
        <Setter Property="Padding" Value="8,6" />
        <Setter Property="HorizontalContentAlignment" Value="Left" />
    </Style>

    <Style TargetType="{x:Type TabControl}">
        <Setter Property="Background" Value="Transparent" />
        <Setter Property="BorderBrush" Value="{StaticResource BorderSubtle}" />
        <Setter Property="BorderThickness" Value="0,1,0,0" />
        <Setter Property="Padding" Value="0,12,0,0" />
    </Style>

    <Style TargetType="{x:Type TabItem}">
        <Setter Property="Foreground" Value="{StaticResource InkMuted}" />
        <Setter Property="Background" Value="Transparent" />
        <Setter Property="Padding" Value="14,8" />
        <Setter Property="Template">
            <Setter.Value>
                <ControlTemplate TargetType="{x:Type TabItem}">
                    <Border x:Name="TabBorder"
                            Background="{TemplateBinding Background}"
                            BorderBrush="Transparent"
                            BorderThickness="0,0,0,2"
                            Padding="{TemplateBinding Padding}"
                            Margin="0,0,6,0">
                        <ContentPresenter ContentSource="Header" VerticalAlignment="Center" HorizontalAlignment="Center" />
                    </Border>
                    <ControlTemplate.Triggers>
                        <Trigger Property="IsMouseOver" Value="True">
                            <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
                        </Trigger>
                        <Trigger Property="IsSelected" Value="True">
                            <Setter TargetName="TabBorder" Property="Background" Value="#192136" />
                            <Setter TargetName="TabBorder" Property="BorderBrush" Value="{StaticResource AccentBrush}" />
                            <Setter Property="Foreground" Value="#FFFFFF" />
                        </Trigger>
                    </ControlTemplate.Triggers>
                </ControlTemplate>
            </Setter.Value>
        </Setter>
    </Style>

    <Style TargetType="{x:Type GroupBox}">
        <Setter Property="Background" Value="#121829" />
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="BorderBrush" Value="{StaticResource BorderSubtle}" />
        <Setter Property="BorderThickness" Value="1" />
        <Setter Property="Padding" Value="12" />
    </Style>

    <Style TargetType="{x:Type Expander}">
        <Setter Property="Foreground" Value="{StaticResource InkPrimary}" />
        <Setter Property="Background" Value="#141B2D" />
        <Setter Property="BorderBrush" Value="{StaticResource BorderSubtle}" />
        <Setter Property="BorderThickness" Value="1" />
        <Setter Property="Padding" Value="10" />
    </Style>

    <Style TargetType="{x:Type ScrollBar}">
        <Setter Property="Background" Value="#101524" />
        <Setter Property="Foreground" Value="#3D4B70" />
        <Setter Property="Width" Value="10" />
    </Style>
</ResourceDictionary>
""";

        var dict = (ResourceDictionary)XamlReader.Parse(darkThemeXaml);
        resources.MergedDictionaries.Add(dict);
    }

    internal static SolidColorBrush Brush(string color) => BrushCache.GetOrAdd(color, static key =>
    {
        var brush = (SolidColorBrush)new BrushConverter().ConvertFromString(key)!;
        brush.Freeze();
        return brush;
    });
}

public sealed class MainWindow : Window
{
    [DllImport("dwmapi.dll", PreserveSig = true)]
    private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);
    private const int DwmwaUseImmersiveDarkMode = 20;

    private readonly WorkspaceContext _context = new();
    private readonly ServerController _server = new();
    private readonly ContentControl _content = new();
    private readonly TextBlock _status = new() { Text = "Offline · no local service connected", Margin = new Thickness(18, 8, 18, 8) };
    private readonly TextBlock _connectionLabel = new() { Text = "OFFLINE", Foreground = Program.Brush("#BDC7E4"), Margin = new Thickness(6, 12, 0, 0), FontSize = 11, FontWeight = FontWeights.SemiBold };
    private readonly Dictionary<string, Func<FrameworkElement>> _pageFactories = new();
    private readonly Dictionary<string, FrameworkElement> _pages = new();

    public MainWindow()
    {
        Title = "Hollow for Windows";
        Width = 1380; Height = 860; MinWidth = 860; MinHeight = 600;
        Background = Program.Brush("#0B0E19"); Foreground = Program.Brush("#EDF0FF");
        FontFamily = new FontFamily("Segoe UI");
        WindowStartupLocation = WindowStartupLocation.CenterScreen;
        _context.StatusChanged += (message, error) =>
        {
            _status.Text = message;
            _status.Foreground = Program.Brush(error ? "#FFB6BE" : "#C8D1EB");
        };
        _context.ConnectionChanged += (_, _) =>
        {
            var connected = _context.Api is not null;
            _connectionLabel.Text = connected ? "LOCAL SERVICE CONNECTED" : "OFFLINE";
            _connectionLabel.Foreground = Program.Brush(connected ? "#6EE7B7" : "#BDC7E4");
        };
        Closed += (_, _) =>
        {
            _context.Dispose();
            _server.Dispose();
        };

        // Lazy page creation avoids a 5-tab thundering herd on connect.
        _pageFactories["Connection"] = () => new ConnectionView(_context, _server);
        _pageFactories["Workspace & profiles"] = () => new ProfilesView(_context);
        _pageFactories["Proxies & identities"] = () => new ConnectionsView(_context);
        _pageFactories["Cookies & fingerprint"] = () => new DiagnosticsView(_context);
        _pageFactories["Agents & automation"] = () => new AgentsView(_context);
        _pageFactories["Archives & settings"] = () => new ManagementView(_context);

        var root = new DockPanel();
        var top = new Border { Background = Program.Brush("#121827"), BorderBrush = Program.Brush("#303A51"), BorderThickness = new Thickness(0, 0, 0, 1), Padding = new Thickness(22, 14, 22, 14) };
        var titleRow = new DockPanel();
        var brandStack = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        brandStack.Children.Add(BuildHexMark(22));
        brandStack.Children.Add(new TextBlock { Text = "HOLLOW", FontSize = 18, FontWeight = FontWeights.Bold, Foreground = Program.Brush("#F6F8FC"), VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(10, 0, 0, 0) });
        var release = new TextBlock { Text = "WINDOWS · LOCAL-FIRST", Foreground = Program.Brush("#7496FF"), VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Right, FontSize = 11, FontWeight = FontWeights.SemiBold };
        DockPanel.SetDock(release, Dock.Right); titleRow.Children.Add(release); titleRow.Children.Add(brandStack); top.Child = titleRow;
        DockPanel.SetDock(top, Dock.Top); root.Children.Add(top);
        var bottom = new Border { Background = Program.Brush("#121827"), BorderBrush = Program.Brush("#303A51"), BorderThickness = new Thickness(0, 1, 0, 0), Child = _status };
        DockPanel.SetDock(bottom, Dock.Bottom); root.Children.Add(bottom);
        var side = new Border { Width = 236, Background = Program.Brush("#111725"), BorderBrush = Program.Brush("#303A51"), BorderThickness = new Thickness(0, 0, 1, 0), Padding = new Thickness(14) };
        var sideContent = new StackPanel();
        sideContent.Children.Add(new TextBlock { Text = "WORKSPACE", FontSize = 11, FontWeight = FontWeights.SemiBold, Foreground = Program.Brush("#9DA9C9"), Margin = new Thickness(8, 4, 0, 10) });
        var navigation = new ListBox { Background = Brushes.Transparent, BorderThickness = new Thickness(0), Foreground = Program.Brush("#EDF0FF") };
        foreach (var name in _pageFactories.Keys) navigation.Items.Add(name);
        navigation.SelectionChanged += (_, _) =>
        {
            if (navigation.SelectedItem is string page)
            {
                if (!_pages.TryGetValue(page, out var view))
                {
                    view = _pageFactories[page]();
                    _pages[page] = view;
                }
                _content.Content = view;
            }
        };
        sideContent.Children.Add(navigation); sideContent.Children.Add(_connectionLabel); side.Child = sideContent;
        DockPanel.SetDock(side, Dock.Left); root.Children.Add(side);
        root.Children.Add(_content); Content = root;
        navigation.SelectedIndex = 0;
    }

    protected override void OnSourceInitialized(EventArgs e)
    {
        base.OnSourceInitialized(e);
        try
        {
            var hwnd = new WindowInteropHelper(this).Handle;
            if (hwnd != IntPtr.Zero)
            {
                var dark = 1;
                _ = DwmSetWindowAttribute(hwnd, DwmwaUseImmersiveDarkMode, ref dark, sizeof(int));
            }
        }
        catch { }
    }

    private static Canvas BuildHexMark(double size)
    {
        var canvas = new Canvas { Width = size, Height = size };
        var cx = size / 2.0;
        var cy = size / 2.0;
        var r = size * 0.175;
        var spacing = Math.Sqrt(3.0) * r * 1.06;
        var gradient = new LinearGradientBrush(
            (Color)ColorConverter.ConvertFromString("#A3B8FF")!,
            (Color)ColorConverter.ConvertFromString("#5B79F2")!,
            new Point(0.5, 0),
            new Point(0.5, 1));
        gradient.Freeze();

        var centers = new List<(double X, double Y)> { (cx, cy) };
        for (var deg = 0; deg < 360; deg += 60)
        {
            var rad = deg * Math.PI / 180.0;
            centers.Add((cx + spacing * Math.Cos(rad), cy + spacing * Math.Sin(rad)));
        }

        foreach (var (hx, hy) in centers)
        {
            var poly = new System.Windows.Shapes.Polygon { Fill = gradient };
            for (var i = 0; i < 6; i++)
            {
                var angle = (-90.0 + i * 60.0) * Math.PI / 180.0;
                poly.Points.Add(new Point(hx + r * Math.Cos(angle), hy + r * Math.Sin(angle)));
            }
            canvas.Children.Add(poly);
        }
        return canvas;
    }
}

public sealed class ConnectionView : UserControl
{
    private readonly WorkspaceContext _context;
    private readonly ServerController _server;
    private readonly TextBox _directory = new() { Text = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Hollow") };
    private readonly TextBox _port = new() { Text = "8787", Width = 110, HorizontalAlignment = HorizontalAlignment.Left };
    private readonly TextBox _scopedToken = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly Button _startLocal = new() { Content = "Start local service & connect" };
    private readonly Button _connect = new() { Content = "Connect to running service" };
    private readonly Button _disconnect = new() { Content = "Disconnect" };
    private readonly TextBlock _binaryNote = new() { Foreground = Program.Brush("#AEB8D6"), Margin = new Thickness(0, 0, 0, 14) };
    private readonly TextBlock _result = new() { Text = "Not connected.", Margin = new Thickness(0, 12, 0, 0) };
    private CancellationTokenSource? _connectionAttempt;

    public ConnectionView(WorkspaceContext context, ServerController server)
    {
        _context = context;
        _server = server;
        AutomationProperties.SetName(_directory, "Hollow data folder");
        AutomationProperties.SetName(_port, "Local API port");
        AutomationProperties.SetName(_scopedToken, "Optional bearer token override");

        var detected = ServerController.ResolveApiBinary();
        _startLocal.IsEnabled = detected is not null;
        _binaryNote.Text = detected is not null
            ? $"Embedded service detected at {detected}. Click “Start local service & connect” or attach to an already-running instance."
            : "No bundled hollow-api.exe was detected beside this client. Start hollow-api.exe separately (or place it in this app's folder / %LOCALAPPDATA%\\Hollow\\bin) and connect below.";

        var body = new StackPanel { Margin = new Thickness(32), MaxWidth = 780, HorizontalAlignment = HorizontalAlignment.Left };
        body.Children.Add(new TextBlock { Text = "Connect your workspace.", FontSize = 30, FontWeight = FontWeights.SemiBold, Margin = new Thickness(0, 0, 0, 10) });
        body.Children.Add(_binaryNote);
        body.Children.Add(new TextBlock { Text = "Hollow data folder", FontWeight = FontWeights.SemiBold });
        body.Children.Add(_directory);
        var browse = new Button { Content = "Choose folder", HorizontalAlignment = HorizontalAlignment.Left };
        browse.Click += (_, _) =>
        {
            var dialog = new OpenFolderDialog { Title = "Choose your Hollow data folder" };
            if (dialog.ShowDialog() == true) _directory.Text = dialog.FolderName;
        };
        body.Children.Add(browse);
        body.Children.Add(new TextBlock { Text = "Local API port", FontWeight = FontWeights.SemiBold, Margin = new Thickness(0, 12, 0, 0) });
        body.Children.Add(_port);
        body.Children.Add(new TextBlock { Text = "Scoped token override (optional — leave blank to read api.token)", FontWeight = FontWeights.SemiBold, Margin = new Thickness(0, 12, 0, 0) });
        body.Children.Add(_scopedToken);
        body.Children.Add(new TextBlock { Text = "The client talks exclusively to 127.0.0.1 using Bearer authentication and accepts either the root 64-hex api.token or a revocable hlw_tok_ scoped token.", Foreground = Program.Brush("#AEB8D6"), Margin = new Thickness(0, 4, 0, 14) });
        var actions = new WrapPanel();
        _startLocal.Click += StartLocalClicked;
        _connect.Click += ConnectClicked;
        _disconnect.Click += (_, _) =>
        {
            _connectionAttempt?.Cancel();
            _context.Disconnect();
            _server.Stop();
            _result.Text = "Disconnected.";
            _context.Report("Offline · no local service connected");
        };
        actions.Children.Add(_startLocal);
        actions.Children.Add(_connect);
        actions.Children.Add(_disconnect);
        body.Children.Add(actions);
        body.Children.Add(_result);
        Content = new ScrollViewer { Content = body, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
    }

    private async void StartLocalClicked(object sender, RoutedEventArgs e)
    {
        SetBusy(true);
        using var attempt = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        _connectionAttempt = attempt;
        try
        {
            if (!int.TryParse(_port.Text, out var port) || port is < 1 or > 65535)
                throw new ArgumentException("Enter a valid local port between 1 and 65535.");
            var root = Path.GetFullPath(_directory.Text.Trim());
            _result.Text = "Starting local hollow-api.exe…";
            var client = await _server.StartAndConnectAsync(root, port, attempt.Token);
            _context.Connect(client, root);
            _result.Text = $"Started local service on 127.0.0.1:{port} and connected.";
            _context.Report($"Local Hollow service running on 127.0.0.1:{port}");
        }
        catch (OperationCanceledException)
        {
            _result.Text = "Startup cancelled or timed out.";
            _context.Report(_result.Text, true);
        }
        catch (Exception ex)
        {
            _result.Text = "Could not start local service: " + ex.Message;
            _context.Report(_result.Text, true);
        }
        finally
        {
            _connectionAttempt = null;
            SetBusy(false);
        }
    }

    private async void ConnectClicked(object sender, RoutedEventArgs e)
    {
        SetBusy(true);
        using var attempt = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        _connectionAttempt = attempt;
        HollowApiClient? client = null;
        try
        {
            if (!int.TryParse(_port.Text, out var port) || port is < 1 or > 65535)
                throw new ArgumentException("Enter a valid local port between 1 and 65535.");
            var root = Path.GetFullPath(_directory.Text.Trim());
            var token = _scopedToken.Text.Trim();
            if (token.Length == 0)
            {
                using var reader = new StreamReader(Path.Combine(root, "api.token"), Encoding.UTF8);
                var tokenBuffer = new char[1025];
                var count = await reader.ReadBlockAsync(tokenBuffer.AsMemory(), attempt.Token);
                if (count > 1024) throw new InvalidOperationException("The token file is unexpectedly large.");
                token = new string(tokenBuffer, 0, count).Trim();
            }
            client = new HollowApiClient(port, token);
            await client.VerifyHealthAsync(attempt.Token);
            attempt.Token.ThrowIfCancellationRequested();
            _context.Connect(client, root);
            client = null;
            _result.Text = $"Connected to local Hollow service on 127.0.0.1:{port}.";
            _context.Report($"Local Hollow service connected (127.0.0.1:{port})");
        }
        catch (OperationCanceledException)
        {
            client?.Dispose();
            var priorConnection = _context.Api is not null ? " The previous connection remains active." : "";
            _result.Text = "Connection cancelled or timed out." + priorConnection;
            _context.Report(_result.Text, true);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or ArgumentException or InvalidOperationException or HttpRequestException or HollowApiException)
        {
            client?.Dispose();
            var priorConnection = _context.Api is not null ? " The previous connection remains active." : "";
            _result.Text = "Connection failed: " + ex.Message + priorConnection;
            _context.Report("Connection failed. Check the local service and token file." + priorConnection, true);
        }
        finally
        {
            _connectionAttempt = null;
            SetBusy(false);
        }
    }

    private void SetBusy(bool busy)
    {
        _connect.IsEnabled = !busy;
        _startLocal.IsEnabled = !busy && ServerController.ResolveApiBinary() is not null;
    }
}
