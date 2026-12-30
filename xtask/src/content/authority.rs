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

use super::Finding;

/// The file that lists the allowed settings, which a finding about the list names.
pub(super) const LIST: &str = "xtask/src/content/authority.rs";

/// One file that may turn validation off.
pub(super) struct Allowed {
    path: &'static str,
    /// How many settings in the file turn validation off. Another number fails,
    /// so a new one needs a change here, and so does a removed one.
    count: usize,
    reason: &'static str,
}

const fn allow(path: &'static str, count: usize, reason: &'static str) -> Allowed {
    Allowed {
        path,
        count,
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
        "README.md",
        1,
        "The quick start signs the Azure CLI in, which reaches the local authority only with instance discovery off.",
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
    allow(
        "crates/azure-double/tests/cloud_register.rs",
        1,
        "Signs the released Azure CLI in at a registered local authority.",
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
        2,
        "Gives the Bash and PowerShell steps that sign the Azure CLI in at the local authority.",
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
        4,
        "Gives the Azure CLI sign-in steps, records the setting as a client gap, and describes the tests that use it.",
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
    allow(
        "tests/acceptance/app-configuration/dotnet/Program.cs",
        1,
        "Signs Azure Identity for .NET in at the local authority, which it can't validate, to call a store with a token.",
    ),
    allow(
        "tests/acceptance/app-configuration/pack.json",
        1,
        "Records the credential options that the token check runs Azure Identity for .NET with.",
    ),
    allow(
        "tests/acceptance/arm/list_locations_cli.py",
        1,
        "Signs the released Azure CLI in at the local authority to list locations.",
    ),
    allow(
        "tests/acceptance/client-endpoints/azure-cli/probes.sh",
        1,
        "Probes whether the released Azure CLI accepts a plain-HTTP endpoint with discovery off.",
    ),
    allow(
        "tests/acceptance/client-endpoints/cases.json",
        25,
        "Records the settings and outcome of each client endpoint probe.",
    ),
    allow(
        "tests/acceptance/client-endpoints/dotnet/Program.cs",
        4,
        "Probes whether released .NET clients accept a plain-HTTP endpoint with their authority checks off.",
    ),
    allow(
        "tests/acceptance/client-endpoints/python/probes.py",
        4,
        "Probes whether released Python clients accept a plain-HTTP endpoint with their authority checks off.",
    ),
    allow(
        "tests/acceptance/compute/run.py",
        1,
        "Signs Azure Identity for Python in at the isolated local authority to manage scale sets.",
    ),
    allow(
        "tests/acceptance/event-hubs/Program.cs",
        1,
        "Signs Azure Identity for .NET in at the local authority to create the Resource Manager resources that the suite uses.",
    ),
    allow(
        "tests/acceptance/service-bus/Program.cs",
        1,
        "Signs Azure Identity for .NET in at the local authority to create the Resource Manager resources that the suite uses.",
    ),
    allow(
        "tests/acceptance/storage/lifecycle/run.py",
        1,
        "Signs the released Azure CLI in at the local authority to manage storage accounts.",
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
        let hosts = plain[at + name.len()..]
            .trim_start()
            .strip_prefix([':', '='])
            .and_then(|rest| rest.trim_start().strip_prefix('['));
        if hosts.is_some_and(|hosts| !hosts.trim_start().starts_with([']', ','])) {
            found.push(at);
        }
    }
    found.sort_unstable();
    found
        .into_iter()
        .map(|at| plain[..at].matches('\n').count() + 1)
        .collect()
}

/// The text in lowercase, without underscores, quotes, or backslashes, and with
/// a space for each escape such as `\n`, so a value that ends a string literal's
/// line stays a word of its own.
fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars
                .next_if(|next| matches!(next, 'n' | 'r' | 't'))
                .is_some() =>
            {
                plain.push(' ');
            }
            '_' | '"' | '\'' | '`' | '\\' => {}
            _ => plain.push(c.to_ascii_lowercase()),
        }
    }
    plain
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
                         {LIST}."
                    ),
                )
            })
            .collect();
    };
    if lines.len() == entry.count {
        return Vec::new();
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
    vec![Finding::error(
        LIST,
        1,
        format!(
            "The authority validation list allows {allows} in {path}, which has {has}{fix} The \
             entry's reason: {reason}"
        ),
    )]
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
        paths.retain(|path| path != "README.md");
        let findings = stale(&paths);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].to_string().contains("README.md"));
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
}
