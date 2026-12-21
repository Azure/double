using System.Net;
using System.Text.RegularExpressions;

namespace ContosoExpenses.Tests;

/// <summary>One HTML form: where it posts, and the fields a browser would send for it.</summary>
public sealed record Form(Uri Action, Dictionary<string, string> Fields)
{
    /// <summary>Reads the form of <paramref name="html"/> whose opening tag matches <paramref name="pattern"/>.</summary>
    public static Form Read(string html, Uri page, string pattern = "<form")
    {
        var open = Regex.Match(html, pattern + @"[^>]*>", RegexOptions.IgnoreCase);
        Assert.IsTrue(open.Success, $"No form matches {pattern} in:\n{html}");
        var action = Attribute(open.Value, "action") ?? page.AbsoluteUri;
        var end = html.IndexOf("</form>", open.Index, StringComparison.OrdinalIgnoreCase);
        var body = html[open.Index..(end < 0 ? html.Length : end)];
        var fields = new Dictionary<string, string>();
        foreach (Match input in Regex.Matches(body, @"<input[^>]*>", RegexOptions.IgnoreCase))
        {
            if (Attribute(input.Value, "name") is { } name && Attribute(input.Value, "type") is "hidden")
            {
                fields[name] = Attribute(input.Value, "value") ?? string.Empty;
            }
        }
        return new Form(new Uri(page, WebUtility.HtmlDecode(action)), fields);
    }

    public FormUrlEncodedContent With(params (string Name, string Value)[] more)
    {
        var all = new Dictionary<string, string>(Fields);
        foreach (var (name, value) in more)
        {
            all[name] = value;
        }
        return new FormUrlEncodedContent(all);
    }

    private static string? Attribute(string tag, string name)
    {
        var match = Regex.Match(tag, $@"\b{name}\s*=\s*""([^""]*)""", RegexOptions.IgnoreCase);
        return match.Success ? WebUtility.HtmlDecode(match.Groups[1].Value) : null;
    }
}
