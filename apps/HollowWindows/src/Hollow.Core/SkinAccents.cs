namespace Hollow.Core;

/// <summary>
/// Accent choices for the panel and browser skin. The wire values are what the
/// API stores and validates; <c>indigo</c> is kept as the name of the default
/// for compatibility with saved skins and other clients, but it is the shared
/// Hollow accent and is shown to people as "Hollow blue".
/// </summary>
public static class SkinAccents
{
    public const string Default = "indigo";

    public static readonly IReadOnlyList<string> Values = new[] { "indigo", "teal", "amber", "rose", "moss", "slate" };

    /// <summary>The label to show for a wire value.</summary>
    public static string Label(string value) => value switch
    {
        Default => "Hollow blue",
        "" => value,
        _ => char.ToUpperInvariant(value[0]) + value[1..],
    };

    /// <summary>The default accent's colour, from the shared design tokens.</summary>
    public const string DefaultHex = DesignTokens.Dark.Accent;
}
