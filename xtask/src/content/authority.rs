//! The authority validation rule: a tracked file turns off a client's check of
//! its Microsoft Entra authority only when the list here allows it, with a
//! reason.
//!
//! Production clients keep the check on, so a sample, a page, or a test that
//! turns it off teaches or depends on a setup that production doesn't run. The
//! rule reads code, samples, and documentation alike, because a reader copies
//! from each. It reads each name without regard to case, underscores, or quotes,
//! so one spelling covers the Python, .NET, JavaScript, Java, Go, and Azure CLI
//! forms, and a value on the line after its name still counts.
//!
//! The rule reads text, not programs. It reads a value only after `=`, `:`, `,`,
//! `(`, or a `value` key, so it misses prose, a table cell, `??=`, a Python
//! default after a type, a value that a variable holds, and a name that the text
//! builds from parts. A setting that gives a client another discovery address
//! leaves the check on, so it passes.
//!
//! A test whose code signs a client in with the check off is listed as one, so
//! a reader who copies the code copies the warning too, and a build that ships
//! can't hold the setting. Each such setting has [`WARNING`] in the comment
//! directly above it, and only a test build has it: C# compiles it only under
//! the `AZURE_DOUBLE_TEST` symbol, which the project defines only in its `Test`
//! configuration and refuses in `Release`, and every other language keeps it in
//! a test directory, which no package ships.

use std::borrow::Cow;

use super::Finding;

/// The file that lists the allowed settings, which a finding about the list names.
pub(super) const LIST: &str = "xtask/src/content/authority.rs";

/// The warning that the comment directly above each setting in a test's code
/// holds. The rule compares it with the comment's text, without the comment
/// markers and with each run of white space read as one space.
pub(super) const WARNING: &str = "WARNING: Don't keep this setting in production code. It turns \
    off authority validation, so the client doesn't confirm that its sign-in server is a genuine \
    Microsoft one. It's off here only because the client can't validate Azure Double's authority: \
    https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure \
    and https://github.com/Azure/double/issues/986";

/// The C# preprocessor symbol that only a test build defines.
pub(super) const SYMBOL: &str = "AZURE_DOUBLE_TEST";

/// What each C# project that builds a listed test holds, so only its `Test`
/// configuration compiles the settings, and a `Release` build with the symbol
/// fails. The rule compares it with the project's text with each run of white
/// space read as one space.
pub(super) const PROJECT: &str = r#"
  <!-- Only the Test configuration defines AZURE_DOUBLE_TEST, which compiles the settings that turn off authority validation. A Release build with it fails. -->
  <PropertyGroup Condition="'$(Configuration)' == 'Test'">
    <DefineConstants>$(DefineConstants);AZURE_DOUBLE_TEST</DefineConstants>
  </PropertyGroup>
  <Target Name="RefuseTestSettingsInRelease" BeforeTargets="CoreCompile" Condition="'$(Configuration)' == 'Release' And '$(DefineConstants.Contains(`AZURE_DOUBLE_TEST`))' == 'True'">
    <Error Text="AZURE_DOUBLE_TEST compiles settings that turn off authority validation, which production code must not hold. Build with -c Test." />
  </Target>
"#;

/// What a listed file's settings are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    /// A test's code turns the check off to sign a client in, so each setting
    /// needs the warning and only a test build has it.
    Test,
    /// Text names the setting for a reader or another program: a page, a
    /// record of a run, the product's output, or a test's expectation of it.
    Text,
}

/// One file that may turn validation off.
pub(super) struct Allowed {
    path: &'static str,
    /// How many settings in the file turn validation off. Another number fails,
    /// so a new one needs a change here, and so does a removed one.
    count: usize,
    used: Use,
    reason: &'static str,
}

/// Allows text that names a setting.
const fn allow(path: &'static str, count: usize, reason: &'static str) -> Allowed {
    Allowed {
        path,
        count,
        used: Use::Text,
        reason,
    }
}

/// Allows a test's code to turn the check off, with the warning, in a test build only.
const fn test_only(path: &'static str, count: usize, reason: &'static str) -> Allowed {
    Allowed {
        path,
        count,
        used: Use::Test,
        reason,
    }
}

/// Each file that turns validation off, and why it has to.
pub(super) const ALLOWED: &[Allowed] = &[
    allow(
        ".github/workflows/ci-github-action.yml",
        1,
        "Signs the Azure CLI in at the local authority in the job that tests the GitHub Action.",
    ),
    allow(
        "crates/azure-double/src/cli/client.rs",
        1,
        "Builds the environment for the Azure CLI, which signs in at the local authority only with discovery off.",
    ),
    allow(
        "crates/azure-double/src/cli/cloud/settings.rs",
        4,
        "Prints the note and the shell commands that set up the Azure CLI.",
    ),
    test_only(
        "crates/azure-double/tests/cloud_register.rs",
        1,
        "Signs the released Azure CLI in at a registered local authority. The variable is the Azure CLI's only switch around instance discovery.",
    ),
    allow(
        "crates/azure-double/tests/cloud_settings.rs",
        2,
        "Checks the Azure CLI environment that the product reports.",
    ),
    allow(
        "docs/cli.md",
        1,
        "Tells the reader which setting the Azure CLI needs to sign in.",
    ),
    allow(
        "docs/client-endpoints.md",
        9,
        "Reports the probes of whether released clients accept plain HTTP, run with their authority checks off.",
    ),
    allow(
        "docs/getting-started.md",
        3,
        "Gives the steps that sign the Azure CLI in at the local authority in a container or from Bash or PowerShell.",
    ),
    allow(
        "docs/clients/azure-cli.md",
        2,
        "Gives the Azure CLI sign-in steps, beside the authority check that the setting turns off, and a copy of the sample that a test runs, with its warning.",
    ),
    allow(
        "docs/github-actions.md",
        3,
        "Shows the variable that later Azure CLI steps of a job need to sign in at the local authority.",
    ),
    allow(
        "docs/images/getting-started.tape",
        1,
        "Records the Azure CLI sign-in as a terminal session.",
    ),
    allow(
        "docs/services/arm/README.md",
        2,
        "Describes the Azure CLI tests that use the setting.",
    ),
    allow(
        "docs/services/arm/reference.yaml",
        2,
        "Holds the Resource Manager table row for the test-environment setting that the Azure CLI needs to sign in.",
    ),
    allow(
        "docs/services/entra/README.md",
        9,
        "Records which released clients can't validate the local authority and the setting each one documents.",
    ),
    allow(
        "docs/services/entra/reference.yaml",
        1,
        "Holds the Microsoft Entra ID table row for the test-environment setting that the Azure CLI needs to sign in.",
    ),
    allow(
        "docs/start-azure-double.md",
        1,
        "Tells the reader which variable the Azure CLI needs to sign in at the local authority.",
    ),
    test_only(
        "tests/acceptance/app-configuration/dotnet/Program.cs",
        1,
        "Signs Azure Identity for .NET in at the local authority, which it can't validate, to call a store with a token. Without the setting the sign-in passes only when its lookup at login.microsoftonline.com fails, and the lookup refuses the authority when it reaches Microsoft.",
    ),
    allow(
        "tests/acceptance/app-configuration/pack.json",
        1,
        "Records the credential options that the token check runs Azure Identity for .NET with.",
    ),
    test_only(
        "tests/acceptance/arm/azure-cli-sign-in.sh",
        1,
        "Signs the released Azure CLI in at the local authority, as the Azure CLI page's sample. The variable is the Azure CLI's only switch around instance discovery.",
    ),
    test_only(
        "tests/acceptance/arm/list_locations_cli.py",
        1,
        "Keeps the released Azure CLI signed in at the local authority to list locations. The variable is the Azure CLI's only switch around instance discovery.",
    ),
    test_only(
        "tests/acceptance/client-endpoints/azure-cli/probes.sh",
        1,
        "Probes whether the released Azure CLI accepts a plain-HTTP endpoint with discovery off. The stand-in answers no discovery request, and the setting is the Azure CLI's only switch around it.",
    ),
    allow(
        "tests/acceptance/client-endpoints/cases.json",
        25,
        "Records the settings and outcome of each client endpoint probe.",
    ),
    test_only(
        "tests/acceptance/client-endpoints/dotnet/Program.cs",
        4,
        "Probes whether released .NET clients accept a plain-HTTP endpoint with their authority checks off. The stand-in answers no discovery request, and neither client can validate a local authority.",
    ),
    test_only(
        "tests/acceptance/client-endpoints/python/probes.py",
        4,
        "Probes whether released Python clients accept a plain-HTTP endpoint with their authority checks off. The stand-in answers no discovery request, and Azure Identity for Python can't validate a local authority.",
    ),
    test_only(
        "tests/acceptance/compute/run.py",
        1,
        "Signs Azure Identity for Python in at the isolated local authority to manage scale sets. Azure Identity for Python can't validate a local authority.",
    ),
    test_only(
        "tests/acceptance/event-hubs/Program.cs",
        1,
        "Signs Azure Identity for .NET in at the local authority, which it can't validate, to create the Resource Manager resources that the suite uses.",
    ),
    test_only(
        "tests/acceptance/service-bus/Program.cs",
        1,
        "Signs Azure Identity for .NET in at the local authority, which it can't validate, to create the Resource Manager resources that the suite uses.",
    ),
    test_only(
        "tests/acceptance/storage/lifecycle/run.py",
        1,
        "Signs the released Azure CLI in at the local authority to manage storage accounts. The variable is the Azure CLI's only switch around instance discovery.",
    ),
    allow(
        "tests/acceptance/storage/listing/pack.json",
        1,
        "Records the conditions of the storage account listing check, which runs the Azure CLI with discovery off.",
    ),
    allow(
        "xtask/src/cli_guide.rs",
        1,
        "Holds the text of the CLI guide, which tells the reader which setting the Azure CLI needs to sign in.",
    ),
    allow(
        "xtask/src/client_endpoints/page.rs",
        9,
        "Holds the text of the client endpoint page, which reports probes run with authority checks off.",
    ),
    allow(
        "xtask/tests/lint_content.rs",
        4,
        "Writes the settings into scratch repositories to test this rule.",
    ),
];

/// The values that turn a check off.
const OFF: [&str; 4] = ["false", "0", "no", "off"];
/// The values that turn on a setting that disables a check.
const ON: [&str; 4] = ["true", "1", "yes", "on"];

/// The line of each setting in `text` that turns authority validation off,
/// counted from 1 and in order.
fn settings(text: &str) -> Vec<usize> {
    // Without these characters, `validate_authority`, `validateAuthority`, and
    // `"AZURE_CORE_INSTANCE_DISCOVERY": "false"` compare as plain names and
    // values. Line breaks stay, so a position still gives its line.
    let plain = plain(text);
    found(&plain)
        .into_iter()
        .map(|at| plain[..at].matches('\n').count() + 1)
        .collect()
}

/// The position in `plain` of each setting that turns authority validation
/// off, in order.
fn found(plain: &str) -> Vec<usize> {
    let mut found = Vec::new();
    // Azure CLI's variable and setting, MSAL's options, and Azure Identity's
    // `disable_instance_discovery`.
    for (at, name) in plain.match_indices("instancediscovery") {
        let before = &plain[..at];
        let rest = &plain[at + name.len()..];
        let value = keyed_value(rest).or_else(|| value(rest));
        let off = if before.ends_with("disable") {
            // Java's builder method takes no value.
            rest.starts_with("()") || value.is_some_and(|value| ON.contains(&value))
        } else {
            value.is_some_and(|value| OFF.contains(&value))
                // A Containerfile can set a variable with a space alone.
                || before.ends_with("azurecore")
                    && rest.starts_with(' ')
                    && OFF.contains(&word(rest.trim_start()))
        };
        if off {
            found.push(at);
        }
    }
    for (at, name) in plain.match_indices("validateauthority") {
        if value(&plain[at + name.len()..]).is_some_and(|value| OFF.contains(&value)) {
            found.push(at);
        }
    }
    // MSAL.NET's `WithAuthority` takes `validateAuthority` as its second argument.
    for (at, name) in plain.match_indices("withauthority(") {
        let last = last_argument(&plain[at + name.len()..]);
        if last.is_some_and(|last| last.trim_start_matches('$') == "false") {
            found.push(at);
        }
    }
    // MSAL.js doesn't validate a host that `knownAuthorities` lists.
    for (at, name) in plain.match_indices("knownauthorities") {
        let hosts = list(&plain[at + name.len()..]);
        if hosts.is_some_and(|hosts| !hosts.trim_start().starts_with([']', ','])) {
            found.push(at);
        }
    }
    found.sort_unstable();
    found
}

/// The text in lowercase, without underscores, quotes, or backslashes, and with
/// a space for each escape such as `\n`, so a value that ends a string literal's
/// line stays a word of its own.
fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    kept(text, |_, c| plain.push(c));
    plain
}

/// The position in `text` of each byte of `plain(text)`.
fn origins_of(text: &str) -> Vec<usize> {
    let mut origins = Vec::with_capacity(text.len());
    kept(text, |at, c| {
        origins.extend(std::iter::repeat_n(at, c.len_utf8()));
    });
    origins
}

/// Gives `keep` each character of `plain(text)` and its position in `text`.
fn kept(text: &str, mut keep: impl FnMut(usize, char)) {
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let kept = match c {
            '\\' if chars
                .next_if(|(_, next)| matches!(next, 'n' | 'r' | 't'))
                .is_some() =>
            {
                ' '
            }
            '_' | '"' | '\'' | '`' | '\\' => continue,
            _ => c.to_ascii_lowercase(),
        };
        keep(at, kept);
    }
}

/// The plain text after a `knownAuthorities` name and its `:` or `=` and `[`.
fn list(after_name: &str) -> Option<&str> {
    after_name
        .trim_start()
        .strip_prefix([':', '='])
        .and_then(|rest| rest.trim_start().strip_prefix('['))
}

/// `text` with each `knownAuthorities` list that holds only block comments
/// written as `[]`, padded with spaces so each position keeps its line. The
/// rule then reads the file as it reads the same file with `[]` there, so such
/// a list passes only where `[]` passes. A list counts only in a file where
/// every match of the name in the plain text, even inside a longer name such
/// as `unknownAuthorities`, gives a list, so
/// `knownAuthorities.push(host)` keeps it reported. A list whose comments hold
/// a setting stays, so the rewrite hides no setting from the other checks.
fn without_comment_lists(text: &str) -> Cow<'_, str> {
    let plain = plain(text);
    let lists: Option<Vec<&str>> = plain
        .match_indices("knownauthorities")
        .map(|(at, name)| list(&plain[at + name.len()..]))
        .collect();
    let Some(lists) = lists.filter(|lists| !lists.is_empty()) else {
        return Cow::Borrowed(text);
    };
    let origins = origins_of(text);
    let setting_offsets: Vec<usize> = found(&plain).into_iter().map(|at| origins[at]).collect();
    let mut emptied = Cow::Borrowed(text);
    for hosts in lists {
        let open = origins[plain.len() - hosts.len() - 1] + 1;
        let Some(close) = comments_then_end(&text[open..]) else {
            continue;
        };
        let first = setting_offsets.partition_point(|&at| at < open);
        if setting_offsets
            .get(first)
            .is_some_and(|&at| at <= open + close)
        {
            continue;
        }
        let padding = " ".repeat(close);
        emptied
            .to_mut()
            .replace_range(open..=open + close, &format!("]{padding}"));
    }
    emptied
}

/// The position of the `]` in the original text after a `[`, when the `[`,
/// spaces, tabs, and block comments of ASCII letters, digits, spaces, and tabs,
/// and then the `]` are on one line, and only spaces, tabs, line breaks, `)`,
/// or `}` follow before a `,`, a `;`, or the end of the text. Every language
/// with `//` comments ends such a comment at the same `*/`, and read as data,
/// the list holds only text that starts with `/*`, which no host does. A line
/// comment, a comment that holds other characters, or a value that continues,
/// such as `.concat(host)`, gives `None`.
fn comments_then_end(after_open: &str) -> Option<usize> {
    let mut rest = after_open;
    let mut comments = 0;
    loop {
        rest = rest.trim_start_matches([' ', '\t']);
        let Some(comment) = rest.strip_prefix("/*") else {
            break;
        };
        let body = comment
            .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == ' ' || c == '\t');
        rest = body.strip_prefix("*/")?;
        comments += 1;
    }
    let close = after_open.len() - rest.len();
    let after = rest.strip_prefix(']').filter(|_| comments > 0)?;
    let after = after.trim_start_matches([' ', '\t', '\r', '\n', ')', '}']);
    (after.is_empty() || after.starts_with([',', ';'])).then_some(close)
}

/// The calls that convert a string without changing it, as they read without
/// underscores.
const CONVERSIONS: [&str; 3] = [".into()", ".tostring()", ".toowned()"];

/// The value that the text after a name gives it: the word after `=`, `:`, `,`,
/// or `(`, and after a conversion such as Rust's `T::from(`. Returns `None`
/// when the name isn't followed by one of those.
fn value(rest: &str) -> Option<&str> {
    // A `]` closes a lookup such as `os.environ["NAME"]`.
    let mut rest = rest.trim_start_matches(|c: char| c == ']' || c.is_whitespace());
    // Rust converts a quoted name with a call such as `"NAME".into()`.
    // Another call, such as `.len()`, gives something else than the name.
    while let Some(after) = CONVERSIONS.iter().find_map(|call| rest.strip_prefix(call)) {
        rest = after.trim_start();
    }
    let rest = rest.strip_prefix(['=', ':', ',', '('])?.trim_start();
    // PowerShell writes `$true` and `$false`.
    let rest = rest.trim_start_matches('$');
    let conversion =
        rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == ':' || c == '.');
    Some(match conversion.strip_prefix('(').map(str::trim_start) {
        // A call without arguments, as in `"false".into()`, converts the value before it.
        Some(converted) if !converted.starts_with(')') => word(converted),
        _ => word(rest),
    })
}

/// The value of a `value` key that follows a name, as a Kubernetes or Resource
/// Manager list of variables writes it: `name: NAME`, then `value: "false"`.
fn keyed_value(rest: &str) -> Option<&str> {
    let rest = rest.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
    let rest = rest.strip_prefix("value")?.trim_start();
    let rest = rest.strip_prefix([':', '='])?.trim_start();
    Some(word(rest.trim_start_matches('$')))
}

/// The last argument of a call with two or more, from the text after its
/// opening parenthesis. Brackets nest, so a call inside an argument keeps its
/// own commas.
fn last_argument(call: &str) -> Option<&str> {
    let mut depth = 0_usize;
    let mut start = 0;
    let mut arguments = 0;
    let mut last = "";
    for (at, c) in call.char_indices() {
        let ends = depth == 0 && matches!(c, ',' | ')');
        if ends {
            let argument = call[start..at].trim();
            if !argument.is_empty() {
                last = argument;
                arguments += 1;
            }
            if c == ')' {
                return (arguments > 1).then_some(last);
            }
            start = at + 1;
        }
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    None
}

/// The letters and digits that `text` starts with.
fn word(text: &str) -> &str {
    let end = text
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(text.len());
    &text[..end]
}

/// How many bytes Git reads to tell whether a file is binary: one with a NUL
/// byte among them is.
const BINARY_PREFIX: usize = 8000;

/// Whether the rule reads the file at `path`: every one but its own, which
/// spells out each setting.
pub(super) fn applies(path: &str) -> bool {
    path != LIST
}

/// Checks a file that [`applies`] selects against its entry in `allowed`.
pub(super) fn check(path: &str, text: &str, allowed: &[Allowed]) -> Vec<Finding> {
    // A binary file holds no setting that a reader copies or a program reads.
    if text.bytes().take(BINARY_PREFIX).any(|byte| byte == 0) {
        return Vec::new();
    }
    let original = text;
    let emptied;
    let text = if comment_marker(path) == Some("//") {
        emptied = without_comment_lists(text);
        &emptied
    } else {
        text
    };
    let lines = settings(text);
    let Some(entry) = allowed.iter().find(|entry| entry.path == path) else {
        return lines
            .into_iter()
            .map(|line| {
                Finding::error(
                    path,
                    line,
                    format!(
                        "The line turns off authority validation, which production keeps on. Remove \
                         the setting. If the client can't reach the local authority with validation \
                         on, add the file, its number of settings, and the reason to the list in \
                         {LIST}, and if a test's code signs a client in with it, list the file as \
                         a test's code."
                    ),
                )
            })
            .collect();
    };
    let mut findings = if entry.used == Use::Test {
        // A rewritten list can hide an `#if` or an `#endif` that the original
        // text gives, so each setting has to be guarded in both texts.
        let mut findings = guarded(path, text, &lines);
        if text != original {
            for finding in guarded(path, original, &lines) {
                if !findings.contains(&finding) {
                    findings.push(finding);
                }
            }
        }
        findings
    } else {
        Vec::new()
    };
    if lines.len() == entry.count {
        return findings;
    }
    let allows = if entry.count == 1 {
        "1 setting".to_owned()
    } else {
        format!("{} settings", entry.count)
    };
    let has = match lines.as_slice() {
        [] => "none. Remove the entry.".to_owned(),
        [line] => format!("1, at line {line}."),
        [first @ .., last] => {
            let first: Vec<String> = first.iter().map(ToString::to_string).collect();
            format!("{}, at lines {} and {last}.", lines.len(), first.join(", "))
        }
    };
    let fix = match lines.len() {
        0 => "",
        fewer if fewer < entry.count => " Lower the entry's count and update its reason.",
        _ => " Remove each new setting, or update the entry's count and reason.",
    };
    let reason = entry.reason;
    findings.push(Finding::error(
        LIST,
        1,
        format!(
            "The authority validation list allows {allows} in {path}, which has {has}{fix} The \
             entry's reason: {reason}"
        ),
    ));
    findings
}

/// The marker that starts a line comment in the file at `path`, for the
/// languages whose tests the rule reads.
fn comment_marker(path: &str) -> Option<&'static str> {
    let extension = path.rsplit_once('.')?.1;
    match extension {
        "cs" | "rs" | "js" | "mjs" | "cjs" | "ts" | "go" | "java" => Some("//"),
        "py" | "sh" | "ps1" => Some("#"),
        _ => None,
    }
}

/// Whether the file at `path` has the extension, in any case.
fn has_extension(path: &str, extension: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

/// The text with each run of white space as one space.
fn spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A finding for each line of a test's code that turns validation off without
/// the warning directly above it, or where a build outside tests can hold it.
fn guarded(path: &str, text: &str, settings: &[usize]) -> Vec<Finding> {
    let Some(marker) = comment_marker(path) else {
        return vec![Finding::error(
            LIST,
            1,
            format!(
                "The authority validation list names {path} as a test's code, but the rule reads \
                 comments only in C#, Rust, JavaScript, TypeScript, Go, Java, Python, shell, and \
                 PowerShell files. Move the setting into one, or list the file as text."
            ),
        )];
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut findings = Vec::new();
    let mut seen = Vec::new();
    for &line in settings {
        // Two settings can share a line.
        if seen.contains(&line) {
            continue;
        }
        seen.push(line);
        if !warned(&lines, line, settings, marker) {
            findings.push(Finding::error(
                path,
                line,
                format!(
                    "The line turns off authority validation without the warning in a comment \
                     directly above it. Add a comment that says: {WARNING}"
                ),
            ));
        }
        if !built_for_tests(path, &lines, line) {
            let fix = if has_extension(path, "cs") {
                format!(
                    "Put it between `#if {SYMBOL}` and `#endif`, and give the project the block \
                     that {LIST} holds as PROJECT, so only the Test configuration compiles it."
                )
            } else if has_extension(path, "rs") {
                "Move it into an integration test under a crate's tests directory or into a \
                 `#[cfg(test)]` module."
                    .to_owned()
            } else {
                "Move it into a file under a tests directory, which no package ships.".to_owned()
            };
            findings.push(Finding::error(
                path,
                line,
                format!(
                    "The line turns off authority validation in code that a build outside tests \
                     can hold. {fix}"
                ),
            ));
        }
    }
    findings
}

/// Whether the comment directly above the setting on `line`, counted from 1,
/// holds the warning. Settings on consecutive lines share the comment above the
/// first of them.
fn warned(lines: &[&str], line: usize, settings: &[usize], marker: &str) -> bool {
    let mut first = line;
    while first > 1 && settings.contains(&(first - 1)) {
        first -= 1;
    }
    // The lines before `first`, from the nearest, while each is a comment.
    let mut comment: Vec<&str> = lines[..first - 1]
        .iter()
        .rev()
        .map(|line| line.trim())
        .map_while(|line| line.strip_prefix(marker))
        .collect();
    comment.reverse();
    spaced(&comment.join(" ")).contains(&spaced(WARNING))
}

/// Whether only a test build holds the setting on `line`, counted from 1.
fn built_for_tests(path: &str, lines: &[&str], line: usize) -> bool {
    if has_extension(path, "cs") {
        return in_symbol_block(&lines[..line - 1]);
    }
    in_test_directory(path) || has_extension(path, "rs") && in_test_module(&lines[..line - 1])
}

/// Whether the path names a file under a `tests` directory outside any `src`
/// directory, which holds a crate's integration tests or the repository's test
/// suites.
fn in_test_directory(path: &str) -> bool {
    let mut directories: Vec<&str> = path.split('/').collect();
    directories.pop();
    directories
        .iter()
        .position(|directory| *directory == "tests")
        .is_some_and(|at| !directories[..at].contains(&"src"))
}

/// Whether the lines before a C# setting leave it inside an `#if` of the test
/// symbol, and not in its `#else` or `#elif` branch. Only a real directive
/// counts: one that starts its line outside a block comment and a multiline
/// string.
fn in_symbol_block(before: &[&str]) -> bool {
    let mut open: Vec<bool> = Vec::new();
    let mut state = CSharp::Code;
    for line in before {
        if state == CSharp::Code {
            let directive_text = line.trim_start();
            let directive = |name: &str| {
                directive_text
                    .strip_prefix(name)
                    .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
            };
            if let Some(condition) = directive("#if") {
                let condition = condition.split("//").next().unwrap_or_default().trim();
                open.push(condition == SYMBOL);
                continue;
            } else if directive("#elif").is_some() || directive("#else").is_some() {
                if let Some(branch) = open.last_mut() {
                    *branch = false;
                }
                continue;
            } else if directive("#endif").is_some() {
                open.pop();
                continue;
            } else if directive_text.starts_with('#') {
                continue;
            }
        }
        state = csharp_after(state, line);
    }
    open.contains(&true)
}

/// What a C# line can leave open for the next line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CSharp {
    Code,
    BlockComment,
    /// A verbatim string, `@"..."`, in which `""` is a quote.
    Verbatim,
    /// A raw string that the given number of quotes closes.
    Raw(usize),
}

/// The state that the C# `line` leaves open, starting in `state`.
fn csharp_after(mut state: CSharp, line: &str) -> CSharp {
    let chars: Vec<char> = line.chars().collect();
    let quotes = |from: usize| chars[from..].iter().take_while(|c| **c == '"').count();
    let mut i = 0;
    while i < chars.len() {
        let next = chars.get(i + 1).copied();
        match state {
            CSharp::Code => match chars[i] {
                '/' if next == Some('/') => break,
                '/' if next == Some('*') => {
                    state = CSharp::BlockComment;
                    i += 1;
                }
                '"' => {
                    let run = quotes(i);
                    let verbatim = chars[..i]
                        .iter()
                        .rev()
                        .take_while(|c| matches!(c, '@' | '$'))
                        .any(|c| *c == '@');
                    if verbatim {
                        state = CSharp::Verbatim;
                    } else if run >= 3 {
                        state = CSharp::Raw(run);
                        i += run - 1;
                    } else {
                        i = skip_quoted(&chars, i, '"');
                    }
                }
                '\'' => i = skip_quoted(&chars, i, '\''),
                _ => {}
            },
            CSharp::BlockComment => {
                if chars[i] == '*' && next == Some('/') {
                    state = CSharp::Code;
                    i += 1;
                }
            }
            CSharp::Verbatim => {
                if chars[i] == '"' {
                    if next == Some('"') {
                        i += 1;
                    } else {
                        state = CSharp::Code;
                    }
                }
            }
            CSharp::Raw(closing) => {
                if chars[i] == '"' && quotes(i) >= closing {
                    state = CSharp::Code;
                    i += quotes(i) - 1;
                }
            }
        }
        i += 1;
    }
    state
}

/// The index of the quote that closes the literal opened at `start`, with
/// backslash escapes, or the last index when the line ends first.
fn skip_quoted(chars: &[char], start: usize, quote: char) -> usize {
    let mut i = start + 1;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            c if c == quote => return i,
            _ => {}
        }
        i += 1;
    }
    chars.len()
}

/// Whether the lines before a Rust setting leave it inside a module that
/// `#[cfg(test)]` marks, written in the same file. Braces count only in code,
/// not in comments or literals.
fn in_test_module(before: &[&str]) -> bool {
    let mut marked = false;
    // The depth of braces inside the open test module, when one is open.
    let mut depth: Option<usize> = None;
    for line in rust_code(before) {
        let line = line.trim();
        if let Some(inside) = depth.as_mut() {
            for c in line.chars() {
                match c {
                    '{' => *inside += 1,
                    '}' => *inside = inside.saturating_sub(1),
                    _ => {}
                }
            }
            if *inside == 0 {
                depth = None;
            }
        } else if line == "#[cfg(test)]" {
            marked = true;
        } else if marked && line.starts_with("mod ") && line.ends_with('{') {
            depth = Some(1);
            marked = false;
        } else if !(marked && line.starts_with("#[")) {
            marked = false;
        }
    }
    depth.is_some()
}

/// What Rust text can leave open at the end of a line.
#[derive(Clone, Copy)]
enum Rust {
    Code,
    /// A block comment, nested to the given depth.
    BlockComment(usize),
    String,
    /// A raw string that a quote and the given number of `#` close.
    Raw(usize),
}

/// The Rust lines with each comment and each string and character literal
/// blanked, so that only code remains.
fn rust_code(lines: &[&str]) -> Vec<String> {
    let mut state = Rust::Code;
    let mut code = Vec::new();
    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        let mut kept = String::new();
        let mut i = 0;
        while i < chars.len() {
            let next = chars.get(i + 1).copied();
            match state {
                Rust::Code => {
                    let identifier = |at: usize| {
                        at < chars.len() && (chars[at].is_alphanumeric() || chars[at] == '_')
                    };
                    let hashes = chars[i + 1..].iter().take_while(|c| **c == '#').count();
                    let raw_start = chars[i] == 'r'
                        && chars.get(i + 1 + hashes) == Some(&'"')
                        && (i == 0
                            || !identifier(i - 1)
                            || chars[i - 1] == 'b' && (i == 1 || !identifier(i - 2)));
                    match chars[i] {
                        '/' if next == Some('/') => i = chars.len() - 1,
                        '/' if next == Some('*') => {
                            state = Rust::BlockComment(1);
                            i += 1;
                        }
                        _ if raw_start => {
                            state = Rust::Raw(hashes);
                            i += hashes + 1;
                        }
                        '"' => state = Rust::String,
                        '\'' if next == Some('\\') => {
                            i = skip_quoted(&chars, i, '\'');
                        }
                        '\'' if chars.get(i + 2) == Some(&'\'') => i += 2,
                        c => kept.push(c),
                    }
                }
                Rust::BlockComment(depth) => {
                    if chars[i] == '/' && next == Some('*') {
                        state = Rust::BlockComment(depth + 1);
                        i += 1;
                    } else if chars[i] == '*' && next == Some('/') {
                        state = if depth == 1 {
                            Rust::Code
                        } else {
                            Rust::BlockComment(depth - 1)
                        };
                        i += 1;
                    }
                }
                Rust::String => match chars[i] {
                    '\\' => i += 1,
                    '"' => state = Rust::Code,
                    _ => {}
                },
                Rust::Raw(closing) => {
                    if chars[i] == '"'
                        && chars[i + 1..].iter().take_while(|c| **c == '#').count() >= closing
                    {
                        state = Rust::Code;
                        i += closing;
                    }
                }
            }
            i += 1;
        }
        code.push(kept);
    }
    code
}

/// The C# projects beside each listed C# test, which define the test symbol.
pub(super) fn projects<'a>(allowed: &[Allowed], paths: &'a [String]) -> Vec<&'a String> {
    let directories: Vec<&str> = allowed
        .iter()
        .filter(|entry| entry.used == Use::Test && has_extension(entry.path, "cs"))
        .filter(|entry| paths.iter().any(|path| path == entry.path))
        .map(|entry| directory(entry.path))
        .collect();
    paths
        .iter()
        .filter(|path| has_extension(path, "csproj") && directories.contains(&directory(path)))
        .collect()
}

fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(directory, _)| directory)
}

/// A finding for each listed C# test with no project beside it, and for each
/// such project, of the texts in `projects`, that lacks the block that defines
/// the test symbol for tests alone.
pub(super) fn check_projects(
    allowed: &[Allowed],
    paths: &[String],
    projects: &[(&String, String)],
) -> Vec<Finding> {
    let mut findings = Vec::new();
    for entry in allowed
        .iter()
        .filter(|entry| entry.used == Use::Test && has_extension(entry.path, "cs"))
        .filter(|entry| paths.iter().any(|path| path == entry.path))
    {
        if !projects
            .iter()
            .any(|(project, _)| directory(project) == directory(entry.path))
        {
            findings.push(Finding::error(
                entry.path,
                1,
                format!(
                    "No C# project beside the file defines {SYMBOL} for tests alone. Add a \
                     project with the block that {LIST} holds as PROJECT."
                ),
            ));
        }
    }
    let block = spaced(PROJECT);
    for (project, text) in projects {
        if !spaced(text).contains(&block) {
            findings.push(Finding::error(
                project,
                1,
                format!(
                    "The project builds a test that turns off authority validation, but lacks \
                     the block that {LIST} holds as PROJECT, which defines {SYMBOL} only in the \
                     Test configuration and fails a Release build that defines it."
                ),
            ));
        }
    }
    findings
}

/// Finds each listed file that the repository no longer tracks, so the list
/// shrinks when a file goes. A repository without the list's file has nothing
/// to compare.
pub(super) fn stale(paths: &[String]) -> Vec<Finding> {
    if !paths.iter().any(|path| path == LIST) {
        return Vec::new();
    }
    ALLOWED
        .iter()
        .filter(|entry| !paths.iter().any(|path| path == entry.path))
        .map(|entry| {
            Finding::error(
                LIST,
                1,
                format!(
                    "The authority validation list names {}, which Git doesn't track. Remove the entry.",
                    entry.path
                ),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The settings in a file whose comments start with `//`, such as JavaScript.
    fn slash_settings(text: &str) -> Vec<usize> {
        settings(&without_comment_lists(text))
    }

    #[test]
    fn each_ecosystem_form_that_turns_validation_off_is_found() {
        for text in [
            // Azure CLI.
            "export AZURE_CORE_INSTANCE_DISCOVERY=false",
            "export AZURE_CORE_INSTANCE_DISCOVERY='False'",
            "$env:AZURE_CORE_INSTANCE_DISCOVERY = 'false'",
            "set AZURE_CORE_INSTANCE_DISCOVERY=0",
            "-e AZURE_CORE_INSTANCE_DISCOVERY=no",
            "ENV AZURE_CORE_INSTANCE_DISCOVERY off",
            "  AZURE_CORE_INSTANCE_DISCOVERY: \"false\"",
            "environment[\"AZURE_CORE_INSTANCE_DISCOVERY\"] = \"false\"",
            "(\"AZURE_CORE_INSTANCE_DISCOVERY\", T::from(\"false\"))",
            "\"\\n  AZURE_CORE_INSTANCE_DISCOVERY=false\\n\",",
            "az config set core.instance_discovery=false",
            "[core]\ninstance_discovery = no",
            // MSAL for Python, .NET, JavaScript, Java, and Go.
            "ConfidentialClientApplication(id, instance_discovery=False)",
            "PublicClientApplication(id, validate_authority=False)",
            ".WithAuthority(authority, validateAuthority: false)",
            ".WithAuthority(authority, false)",
            ".WithInstanceDiscovery(false)",
            "{ auth: { validateAuthority: false } }",
            ".validateAuthority(false)",
            ".instanceDiscovery(false)",
            "confidential.WithInstanceDiscovery(false)",
            "knownAuthorities: [\"localhost:7402\"],",
            // Azure Identity.
            "ClientSecretCredential(t, c, s, disable_instance_discovery=True)",
            "new ClientSecretCredentialOptions { DisableInstanceDiscovery = true }",
            "new ClientSecretCredential(t, c, s, { disableInstanceDiscovery: true })",
            "azidentity.ClientSecretCredentialOptions{DisableInstanceDiscovery: true}",
            "new ClientSecretCredentialBuilder().disableInstanceDiscovery()",
            "options = {\"disable_instance_discovery\": True}",
        ] {
            assert_eq!(settings(text).len(), 1, "{text}");
        }
    }

    #[test]
    fn with_authority_is_read_to_its_own_closing_parenthesis() {
        for text in [
            ".WithAuthority(new Uri(authority), false)",
            ".WithAuthority(GetAuthority(), false)",
            ".WithAuthority(\n    new Uri(Get(authority, tenant)),\n    false)",
            ".WithAuthority(AzureCloudInstance.AzurePublic, tenant, false)",
            ".WithAuthority($authority, $false)",
        ] {
            assert_eq!(settings(text).len(), 1, "{text}");
        }
        for text in [
            ".WithAuthority(Get(authority, false))",
            ".WithAuthority(new Uri(authority), true); Run(x, false)",
            ".WithAuthority(GetAuthority(false))",
        ] {
            assert_eq!(settings(text), Vec::<usize>::new(), "{text}");
        }
    }

    #[test]
    fn a_method_call_after_a_quoted_name_is_skipped() {
        for call in ["into", "to_string", "to_owned"] {
            let pair = format!("(\"AZURE_CORE_INSTANCE_DISCOVERY\".{call}(), \"false\".{call}())");
            assert_eq!(settings(&pair).len(), 1, "{pair}");
        }
        let assertion = "assert_eq!(config.instance_discovery.len(), 0);";
        assert_eq!(settings(assertion), [0; 0], "{assertion}");
    }

    #[test]
    fn a_powershell_value_is_read_after_its_dollar_sign() {
        for text in [
            "$o.DisableInstanceDiscovery = $true",
            "$builder.WithInstanceDiscovery($false)",
        ] {
            assert_eq!(settings(text).len(), 1, "{text}");
        }
    }

    #[test]
    fn a_value_key_after_the_name_gives_the_value() {
        for text in [
            "- name: AZURE_CORE_INSTANCE_DISCOVERY\n  value: \"false\"",
            "{\"name\": \"AZURE_CORE_INSTANCE_DISCOVERY\", \"value\": \"false\"}",
            "{\n  \"name\": \"AZURE_CORE_INSTANCE_DISCOVERY\",\n  \"value\": \"false\"\n}",
            "{ name: 'AZURE_CORE_INSTANCE_DISCOVERY', value: 'false' }",
        ] {
            assert_eq!(settings(text).len(), 1, "{text}");
        }
        for text in [
            "- name: AZURE_CORE_INSTANCE_DISCOVERY\n  value: \"true\"",
            "- name: AZURE_CORE_INSTANCE_DISCOVERY\n- name: OTHER\n  value: \"false\"",
        ] {
            assert_eq!(settings(text), Vec::<usize>::new(), "{text}");
        }
    }

    #[test]
    fn a_file_is_binary_only_with_a_nul_byte_near_its_start() {
        let setting = "validate_authority=False\n";
        assert_eq!(check("a.py", &format!("\0{setting}"), ALLOWED), []);
        let late = format!("{setting}{}\0", " ".repeat(8000));
        assert_eq!(check("a.py", &late, ALLOWED).len(), 1);
    }

    #[test]
    fn a_setting_that_keeps_validation_on_passes() {
        for text in [
            "instance_discovery=True",
            "instance_discovery=discovery",
            "instance_discovery=\"https://localhost:7402/common/discovery/instance\"",
            "validate_authority=True",
            "disable_instance_discovery=False",
            "DisableInstanceDiscovery = false",
            ".WithAuthority(authority)",
            ".WithAuthority(authority, true)",
            "knownAuthorities: []",
            "knownAuthorities?: string[];",
            "export AZURE_CORE_INSTANCE_DISCOVERY=true",
            "Turn instance discovery off with false.",
            "def test_python_certificate_needs_instance_discovery():",
            "\"DisableInstanceDiscovery\",\n\"disableInstanceDiscovery\",",
        ] {
            assert_eq!(settings(text), Vec::<usize>::new(), "{text}");
        }
    }

    #[test]
    fn a_known_authorities_list_of_comments_is_empty() {
        for text in [
            "knownAuthorities: [ /* none */ ]",
            "knownAuthorities: [/* a */ /* b */]",
            "knownAuthorities: [ /* none */ ],\nauthority: \"x\"",
            "new P({ auth: { knownAuthorities: [ /* none */ ] } });",
            "const c = {\n  knownAuthorities: [ /* No hosts */ ]\n};",
        ] {
            assert_eq!(slash_settings(text), Vec::<usize>::new(), "{text}");
        }
        assert_eq!(
            check(
                "Auth.cs",
                "string[] knownAuthorities = [ /* none */ ];",
                ALLOWED
            ),
            []
        );
        assert_eq!(
            check("auth.rs", "let known_authorities = [/* none */];", ALLOWED),
            []
        );
    }

    #[test]
    fn a_host_after_a_comment_is_reported() {
        for text in [
            "knownAuthorities: [ /* local */ \"localhost:7402\" ]",
            "knownAuthorities: [\n  // local\n  \"localhost:7402\",\n]",
            "knownAuthorities: [ /* a */ // b\n 'localhost:7402' ]",
            "knownAuthorities: [\"//localhost:7402\"]",
            "knownAuthorities: [ /* none \"localhost:7402\" ]",
            "knownAuthorities: [/ \"localhost:7402\"]",
            "knownAuthorities: [/* note */ \"\", \"localhost:7402\"]",
            "knownAuthorities: [/* note */ \"]\", \"localhost:7402\"]",
            "knownAuthorities: [/* note */ , \"localhost:7402\"]",
        ] {
            assert_eq!(slash_settings(text), [1], "{text}");
        }
    }

    #[test]
    fn a_line_comment_leaves_the_list_reported() {
        // Languages end a line differently, so only a block comment is skipped.
        for text in [
            "knownAuthorities: [\n    // none\n],",
            "knownAuthorities: [ // none\r\n]",
            "knownAuthorities: [ /* a */ // b\n]",
        ] {
            assert_eq!(slash_settings(text), [1], "{text}");
        }
    }

    #[test]
    fn comments_are_skipped_only_where_slashes_mark_them() {
        let empty = "knownAuthorities: [ /* none */ ]";
        assert_eq!(check("auth.js", empty, ALLOWED), []);
        assert_eq!(check("auth.ts", empty, ALLOWED), []);
        // In YAML, `//localhost:7402` is an entry, and a page reads no comments.
        let host = "knownAuthorities: [ //localhost:7402\n]";
        assert_eq!(check("auth.yaml", host, ALLOWED).len(), 1);
        assert_eq!(check("sign-in.md", empty, ALLOWED).len(), 1);
    }

    #[test]
    fn a_list_that_may_hold_a_host_is_reported() {
        let cases = [
            // YAML in a template string, where `//localhost:7402` is an entry.
            (
                "auth.ts",
                "const yaml = `\nknownAuthorities: [ //localhost:7402\n]\n`;",
            ),
            // Rust block comments nest, so the first `*/` doesn't end the comment.
            (
                "auth.rs",
                "let known_authorities = [/* a /* b */ ] */ \"localhost:7402\"];",
            ),
            // C# ends a `//` comment at U+0085.
            (
                "Auth.cs",
                "string[] knownAuthorities = [ // note\u{85} \"localhost:7402\"\n];",
            ),
            // The list isn't the whole value.
            (
                "auth.js",
                "knownAuthorities: [ /* none */ ].concat(\"localhost:7402\")",
            ),
            (
                "auth.js",
                "knownAuthorities: [ /* none */ ]\n  .concat(\"localhost:7402\")",
            ),
            (
                "auth.js",
                "x = (knownAuthorities = [/* none */]).push(\"localhost:7402\");",
            ),
            // Read as data, the comment's text is the list.
            ("auth.js", "knownAuthorities: [ /* a, localhost:7402 */ ]"),
            (
                "auth.js",
                "s = `knownAuthorities: [ /* # */ ]\nlocalhost:7402]`;",
            ),
            (
                "auth.js",
                "s = \"knownAuthorities: [ /* \" + host + \" */ ]\";",
            ),
            ("auth.js", "s = `knownAuthorities: [ /* ${host} */ ]`;"),
            ("auth.js", "s = \"knownAuthorities: [ /* none */ ]\";"),
            ("Auth.cs", "s = $\"knownAuthorities: [/* none */]{host}\";"),
            ("auth.js", "knownAuthorities: [ /** none */ ]"),
            // The file adds to the list by name.
            (
                "auth.js",
                "knownAuthorities = [/* none */]; knownAuthorities.push(\"localhost:7402\");",
            ),
            (
                "auth.js",
                "const c = { knownAuthorities: [/* none */] };\nc.knownAuthorities.push(\"localhost:7402\");",
            ),
            (
                "auth.js",
                "const knownAuthorities = [/* none */], n = knownAuthorities.push(\"localhost:7402\");",
            ),
            (
                "auth.js",
                "knownAuthorities = [/* none */];\nknownAuthorities[0] = \"localhost:7402\";",
            ),
        ];
        for (path, text) in cases {
            assert_eq!(check(path, text, ALLOWED).len(), 1, "{path}: {text:?}");
        }
    }

    #[test]
    fn a_list_of_comments_reads_like_an_empty_list() {
        // A host that comes another way, such as under another name, passes
        // with either list.
        let cases = [
            ("auth.js", "knownAuthorities: LIST"),
            ("auth.js", "new P({ auth: { knownAuthorities: LIST } });"),
            (
                "auth.js",
                "const a = knownAuthorities = LIST;\na.push(\"localhost:7402\");",
            ),
            (
                "auth.js",
                "const c = { knownAuthorities: LIST };\nObject.values(c)[0].push(\"localhost:7402\");",
            ),
            (
                "auth.js",
                "const c = { knownAuthorities: LIST };\nc.known\\u0041uthorities.push(\"localhost:7402\");",
            ),
            (
                "auth.js",
                "const c = { knownAuthorities: LIST };\nObject.assign(c, { [\"known\" + \"Authorities\"]: [\"localhost:7402\"] });",
            ),
            ("auth.go", "s := \"KNOWN_AUTHORITIES=LIST,localhost:7402\""),
            ("Auth.cs", "string[] knownAuthorities = LIST;"),
            ("auth.rs", "let known_authorities = LIST;"),
        ];
        for (path, text) in cases {
            let comments = check(path, &text.replace("LIST", "[/* none */]"), ALLOWED);
            assert_eq!(comments, [], "{path}: {text:?}");
            assert_eq!(
                check(path, &text.replace("LIST", "[]"), ALLOWED),
                [],
                "{path}: {text:?}"
            );
        }
        // A comment's `*/` doesn't close an outer comment for the test guard.
        let path = "tests/suite/Program.cs";
        let allowed = [test_only(path, 1, "A reason.")];
        let setting = format!(
            "{}    DisableInstanceDiscovery = true,\n",
            warning("    ", "//")
        );
        let text = format!(
            "/*\nstring[] knownAuthorities = LIST;\n#if {SYMBOL}\n// */\n{setting}#endif\n"
        );
        let empty = check(path, &text.replace("LIST", "[]"), &allowed);
        assert_eq!(empty.len(), 1);
        assert_eq!(
            check(path, &text.replace("LIST", "[/* none */]"), &allowed),
            empty
        );
        // Nor does rewriting the list hide an `#endif` that the original text keeps.
        let text = format!(
            "#if {SYMBOL}\n/*\nstring[] knownAuthorities = [/* none */];\n#endif\n// */\n{setting}"
        );
        let findings = messages(&check(path, &text, &allowed));
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings[0].contains("a build outside tests"),
            "{findings:?}"
        );
    }

    #[test]
    fn a_list_of_comments_inside_a_string_reads_like_an_empty_list() {
        let empty = r#"const s = "knownAuthorities: [];";"#;
        let comments = r#"const s = "knownAuthorities: [ /* none */ ];";"#;
        let host = r#"const s = "knownAuthorities: [ /* none */ localhost:7402 ];";"#;

        assert_eq!(slash_settings(empty), [] as [usize; 0]);
        assert_eq!(slash_settings(comments), slash_settings(empty));
        assert_eq!(slash_settings(host), [1]);
    }

    #[test]
    fn a_list_whose_comment_reads_as_a_setting_is_read_as_before() {
        // Rewriting such a list would hide the setting from the other checks,
        // so the list and the setting are both reported, as before.
        for text in [
            "const c = { knownAuthorities: [ /* AzureCoreInstanceDiscovery false */ ] };",
            "const c = { knownAuthorities: [ /* none */ /* AzureCoreInstanceDiscovery off */ ] };",
        ] {
            assert_eq!(settings(text), [1, 1], "{text}");
            assert_eq!(slash_settings(text), settings(text), "{text}");
        }
    }

    #[test]
    fn a_comment_that_holds_a_backslash_is_not_skipped() {
        // Escapes in a string aren't read, so a comment that holds one leaves the
        // list reported, as before: in a string, `\n` or `*\/` can end the comment
        // before a host.
        for text in [
            "s = \"knownAuthorities: [ // none\\n]\";\nconst next = 1;",
            "s = \"knownAuthorities: [ // none\\n 'localhost:7402'\n]\";",
            "s = \"knownAuthorities: [ /* x *\\/ 'localhost:7402' */ ]\";",
            "knownAuthorities: [ // see C:\\repos\n]",
        ] {
            assert_eq!(slash_settings(text), [1], "{text}");
        }
    }

    #[test]
    fn each_setting_is_counted_on_the_line_of_its_name() {
        let text = "a\nMsal(validate_authority=False, instance_discovery=False)\n\
                    env(\n    \"AZURE_CORE_INSTANCE_DISCOVERY\",\n    \"false\",\n)\n";
        assert_eq!(settings(text), [2, 2, 4]);
    }

    #[test]
    fn a_file_off_the_list_fails_on_each_line_and_a_binary_file_passes() {
        let findings = check("a.py", "\nvalidate_authority=False\n", ALLOWED);
        assert_eq!(findings.len(), 1);
        let message = findings[0].to_string();
        assert!(message.starts_with("error: a.py:2: "), "{message}");
        assert!(message.contains(LIST), "{message}");
        assert_eq!(check("a.bin", "\0 validate_authority=False", ALLOWED), []);
        assert!(!applies(LIST));
    }

    #[test]
    fn a_listed_file_passes_only_with_the_number_of_settings_its_entry_gives() {
        let allowed = [allow("a.py", 2, "A reason.")];
        let setting = "validate_authority=False\n";
        assert_eq!(check("a.py", &setting.repeat(2), &allowed), []);
        for (number, expected) in [
            (0, "which has none. Remove the entry."),
            (
                1,
                "which has 1, at line 1. Lower the entry's count and update its reason.",
            ),
            (
                3,
                "which has 3, at lines 1, 2 and 3. Remove each new setting",
            ),
        ] {
            let findings = check("a.py", &setting.repeat(number), &allowed);
            assert_eq!(findings.len(), 1, "{number}");
            let message = findings[0].to_string();
            assert!(message.contains("allows 2 settings in a.py"), "{message}");
            assert!(message.contains(expected), "{message}");
        }
    }

    #[test]
    fn a_listed_file_that_git_does_not_track_is_reported() {
        let mut paths: Vec<String> = ALLOWED.iter().map(|entry| entry.path.to_owned()).collect();
        paths.push(LIST.to_owned());
        assert_eq!(stale(&paths), []);
        paths.retain(|path| path != "docs/getting-started.md");
        let findings = stale(&paths);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].to_string().contains("docs/getting-started.md"));
    }

    #[test]
    fn every_entry_gives_a_reason_and_a_number_and_appears_once() {
        for (index, entry) in ALLOWED.iter().enumerate() {
            assert!(entry.reason.ends_with('.'), "{}", entry.path);
            assert!(entry.count > 0, "{}", entry.path);
            assert!(
                !ALLOWED[..index]
                    .iter()
                    .any(|other| other.path == entry.path),
                "{}",
                entry.path
            );
        }
    }

    /// The warning as comment lines that start with `marker` after `indent`.
    fn warning(indent: &str, marker: &str) -> String {
        let mut lines = vec![String::new()];
        for word in WARNING.split_whitespace() {
            if lines
                .last()
                .is_some_and(|line| !line.is_empty() && line.len() + word.len() > 80)
            {
                lines.push(String::new());
            }
            if let Some(line) = lines.last_mut() {
                line.push(' ');
                line.push_str(word);
            }
        }
        let mut comment = lines
            .iter()
            .map(|line| format!("{indent}{marker}{line}"))
            .collect::<Vec<_>>()
            .join("\n");
        comment.push('\n');
        comment
    }

    fn messages(findings: &[Finding]) -> Vec<String> {
        findings.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_test_setting_passes_only_with_the_warning_directly_above_it() {
        let path = "tests/suite/run.py";
        let allowed = [test_only(path, 1, "A reason.")];
        let setting = "credential = Credential(disable_instance_discovery=True)\n";
        let warned = format!("{}{setting}", warning("", "#"));
        assert_eq!(messages(&check(path, &warned, &allowed)), [""; 0]);
        let indented = format!("def f():\n{}    {setting}", warning("    ", "#"));
        assert_eq!(messages(&check(path, &indented, &allowed)), [""; 0]);

        for text in [
            setting.to_owned(),
            format!("{}\n{setting}", warning("", "#")),
            format!("{}x = 1\n{setting}", warning("", "#")),
            format!("# WARNING: Don't keep this.\n{setting}"),
            format!("{}{setting}", warning("", "//")),
        ] {
            let line = text.lines().count();
            let findings = messages(&check(path, &text, &allowed));
            assert_eq!(findings.len(), 1, "{text}\n{findings:?}");
            assert!(
                findings[0].starts_with(&format!("error: {path}:{line}: ")),
                "{findings:?}"
            );
            assert!(findings[0].contains("without the warning"), "{findings:?}");
        }
    }

    #[test]
    fn settings_on_consecutive_lines_share_one_warning() {
        let path = "tests/probes/Program.cs";
        let allowed = [test_only(path, 2, "A reason.")];
        let chain = "    .WithAuthority(authority, validateAuthority: false)\n    \
                     .WithInstanceDiscovery(false)\n";
        let text = format!("#if {SYMBOL}\n{}{chain}#endif\n", warning("    ", "//"));
        assert_eq!(messages(&check(path, &text, &allowed)), [""; 0]);
        let split = chain.replacen("false)\n", "false)\n    .WithLogging(log)\n", 1);
        let text = format!("#if {SYMBOL}\n{}{split}#endif\n", warning("    ", "//"));
        let findings = messages(&check(path, &text, &allowed));
        assert_eq!(findings.len(), 1, "{findings:?}");
        let last = text.lines().count() - 1;
        assert!(findings[0].contains(&format!(":{last}: ")), "{findings:?}");
    }

    #[test]
    fn a_csharp_setting_passes_only_inside_the_test_symbol_block() {
        let path = "tests/suite/Program.cs";
        let allowed = [test_only(path, 1, "A reason.")];
        let setting = format!(
            "{}    DisableInstanceDiscovery = true,\n",
            warning("    ", "//")
        );
        for (before, after) in [
            (format!("#if {SYMBOL}\n"), "#endif\n"),
            (
                format!("#if {SYMBOL} // Tests alone.\n#if NET10_0\n#endif\n"),
                "#endif\n",
            ),
            (format!("#if {SYMBOL}\n#if NET10_0\n"), "#endif\n#endif\n"),
            (
                format!("/* A note.\n   Still a note. */\nvar s = \"/*\";\n#if {SYMBOL}\n"),
                "#endif\n",
            ),
        ] {
            let text = format!("{before}{setting}{after}");
            assert_eq!(messages(&check(path, &text, &allowed)), [""; 0], "{text}");
        }
        for (before, after) in [
            (String::new(), ""),
            ("#if DEBUG\n".to_owned(), "#endif\n"),
            (format!("#if {SYMBOL}\n#endif\n"), ""),
            (format!("#if {SYMBOL}\n#else\n"), "#endif\n"),
            (format!("#if !{SYMBOL}\n"), "#endif\n"),
            (format!("#if {SYMBOL}X\n"), "#endif\n"),
            (format!("/*\n#if {SYMBOL}\n*/\n"), "/*\n#endif\n*/\n"),
            (format!("/* #if {SYMBOL} */\n"), "/* #endif */\n"),
            (format!("var s = @\"\n#if {SYMBOL}\n\";\n"), ""),
            (format!("var s = @\"\"\"\n#if {SYMBOL}\n\";\n"), ""),
            (format!("var s = $\"\"\"\n#if {SYMBOL}\n\"\"\";\n"), ""),
        ] {
            let text = format!("{before}{setting}{after}");
            let findings = messages(&check(path, &text, &allowed));
            assert_eq!(findings.len(), 1, "{text}\n{findings:?}");
            assert!(
                findings[0].contains("a build outside tests"),
                "{findings:?}"
            );
            assert!(
                findings[0].contains(&format!("#if {SYMBOL}")),
                "{findings:?}"
            );
        }
    }

    #[test]
    fn a_setting_outside_a_test_directory_or_test_module_fails() {
        let python = format!("{}validate_authority=False\n", warning("", "#"));
        for (path, passes) in [
            ("tests/acceptance/run.py", true),
            ("crates/c/tests/run.py", true),
            ("samples/run.py", false),
            ("crates/c/src/tests/run.py", false),
            ("tests.py", false),
        ] {
            let findings = check(path, &python, &[test_only(path, 1, "A reason.")]);
            assert_eq!(findings.is_empty(), passes, "{path}: {findings:?}");
        }
        let rust = format!(
            "{}        (\"AZURE_CORE_INSTANCE_DISCOVERY\", \"false\"),\n",
            warning("        ", "//")
        );
        let module = |text: &str| format!("fn f() {{}}\n\n#[cfg(test)]\nmod tests {{\n{text}}}\n");
        let braces = "    // }\n    /* } /* } */ } */\n    const S: &str = \"}\";\n    \
                      const C: char = '}';\n    const R: &str = r#\"}\"#;\n";
        for (path, text, passes) in [
            ("crates/c/tests/sign_in.rs", rust.clone(), true),
            ("crates/c/src/lib.rs", module(&rust), true),
            (
                "crates/c/src/lib.rs",
                module(&format!("{braces}{rust}")),
                true,
            ),
            ("crates/c/src/lib.rs", rust.clone(), false),
            (
                "crates/c/src/lib.rs",
                format!("#[cfg(test)]\nmod tests {{\n}}\n{rust}"),
                false,
            ),
            (
                "crates/c/src/lib.rs",
                format!(
                    "#[cfg(test)]\nmod tests {{\n{}}}\n{rust}",
                    braces.replace('}', "{")
                ),
                false,
            ),
            (
                "crates/c/src/lib.rs",
                format!("#[cfg(test)]\nfn helper() {{}}\nmod other {{\n{rust}}}\n"),
                false,
            ),
        ] {
            let findings = check(path, &text, &[test_only(path, 1, "A reason.")]);
            assert_eq!(findings.is_empty(), passes, "{path}\n{text}\n{findings:?}");
        }
    }

    #[test]
    fn text_needs_no_warning_and_a_test_in_an_unread_language_fails() {
        let setting = "AZURE_CORE_INSTANCE_DISCOVERY=false\n";
        assert_eq!(
            messages(&check(
                "docs/a.md",
                setting,
                &[allow("docs/a.md", 1, "A reason.")]
            )),
            [""; 0]
        );
        let path = "tests/cases.json";
        let findings = messages(&check(path, setting, &[test_only(path, 1, "A reason.")]));
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings[0].contains(&format!("names {path} as a test's code")),
            "{findings:?}"
        );
    }

    #[test]
    fn a_listed_csharp_test_needs_a_project_that_defines_the_symbol_for_tests_alone() {
        let allowed = [
            test_only("tests/a/Program.cs", 1, "A reason."),
            test_only("tests/b/run.py", 1, "A reason."),
            allow("tests/c/Notes.cs", 1, "A reason."),
        ];
        let paths: Vec<String> = [
            "tests/a/Program.cs",
            "tests/a/A.csproj",
            "tests/a/sub/Other.csproj",
            "tests/b/run.py",
            "tests/b/B.csproj",
            "tests/c/Notes.cs",
            "tests/c/C.csproj",
        ]
        .map(str::to_owned)
        .to_vec();
        let found = projects(&allowed, &paths);
        assert_eq!(found, [&paths[1]]);

        let project =
            |block: &str| format!("<Project Sdk=\"Microsoft.NET.Sdk\">\n{block}</Project>\n");
        let good = project(&PROJECT.replace("  ", "\t"));
        assert_eq!(
            messages(&check_projects(&allowed, &paths, &[(&paths[1], good)])),
            [""; 0]
        );
        let release = project(&PROJECT.replace("'Test'", "'Release'"));
        let findings = messages(&check_projects(&allowed, &paths, &[(&paths[1], release)]));
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings[0].starts_with("error: tests/a/A.csproj:1: "),
            "{findings:?}"
        );
        let findings = messages(&check_projects(&allowed, &paths, &[]));
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings[0].starts_with("error: tests/a/Program.cs:1: No C# project"),
            "{findings:?}"
        );
        assert_eq!(
            messages(&check_projects(&allowed, &paths[3..], &[])),
            [""; 0]
        );
    }
}
