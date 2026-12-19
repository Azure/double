//! Compare factory agent definitions with the routing table and run the session-start hooks.
//!
//! The check prints one JSON report and exits nonzero when it finds a problem.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

const USAGE: &str = "usage: agent-routing --agents <directory> --table <file> --hooks <directory>";

/// Built-in Copilot tool groups an agent definition can grant.
const TOOLS: [&str; 5] = ["read", "search", "edit", "shell", "web"];

/// Front matter fields an agent definition can set.
const FIELDS: [&str; 2] = ["description", "tools"];

#[derive(Debug)]
struct Problem {
    kind: &'static str,
    subject: String,
    message: String,
}

#[derive(Debug, Default)]
struct Report {
    agents: Vec<String>,
    hooks: Vec<&'static str>,
    problems: Vec<Problem>,
}

impl Report {
    fn problem(&mut self, kind: &'static str, subject: &str, message: String) {
        self.problems.push(Problem {
            kind,
            subject: subject.to_owned(),
            message,
        });
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn arguments() -> Result<[PathBuf; 3], String> {
    let mut values: [Option<PathBuf>; 3] = [None, None, None];
    let mut input = env::args_os().skip(1);
    while let Some(flag) = input.next() {
        let slot = match flag.to_str() {
            Some("--agents") => 0,
            Some("--table") => 1,
            Some("--hooks") => 2,
            _ => return Err(format!("unknown argument {}; {USAGE}", flag.display())),
        };
        let value = input
            .next()
            .ok_or_else(|| format!("{} needs a value; {USAGE}", flag.display()))?;
        values[slot] = Some(PathBuf::from(value));
    }
    match values {
        [Some(agents), Some(table), Some(hooks)] => Ok([agents, table, hooks]),
        _ => Err(USAGE.to_owned()),
    }
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path)
        .map(|text| text.replace("\r\n", "\n"))
        .map_err(|error| format!("cannot read {}: {error}", path.display()))
}

fn parse(path: &Path) -> Result<Value, String> {
    serde_json::from_str(&read(path)?)
        .map_err(|error| format!("{} is not JSON: {error}", path.display()))
}

/// Reads the plugin name from `plugin.json` two levels above the agents directory.
fn plugin_name(agents: &Path) -> Result<String, String> {
    let manifest = agents.join("../../plugin.json");
    parse(&manifest)?["name"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{} has no name", manifest.display()))
}

fn unquote(value: &str) -> &str {
    let value = value.trim();
    value
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(value)
}

/// Checks the front matter of one definition and returns its description.
fn definition(name: &str, text: &str, report: &mut Report) -> String {
    let front = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map_or("", |(front, _)| front);
    let mut description = String::new();
    let mut tools = None;
    for line in front.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        match key {
            "description" => unquote(value).clone_into(&mut description),
            "tools" => tools = Some(value.trim()),
            _ => report.problem(
                "field",
                name,
                format!(
                    "{name} sets {key}; agent definitions set only {}",
                    FIELDS.join(" and ")
                ),
            ),
        }
    }
    let list = tools.and_then(|list| list.strip_prefix('[')?.strip_suffix(']'));
    let Some(list) = list else {
        report.problem(
            "tools",
            name,
            format!("{name} must list its tools, such as tools: [read, search]"),
        );
        return description;
    };
    for tool in list.split(',').map(unquote).filter(|tool| !tool.is_empty()) {
        if !TOOLS.contains(&tool) {
            report.problem(
                "tools",
                name,
                format!(
                    "{name} grants {tool}; grants are limited to {}",
                    TOOLS.join(", ")
                ),
            );
        }
    }
    if description.is_empty() {
        report.problem("field", name, format!("{name} has no description"));
    }
    description
}

/// Reads each `*.agent.md` file and returns its description by agent type.
fn definitions(agents: &Path, report: &mut Report) -> Result<BTreeMap<String, String>, String> {
    let plugin = plugin_name(agents)?;
    let mut found = BTreeMap::new();
    let entries = fs::read_dir(agents)
        .map_err(|error| format!("cannot read {}: {error}", agents.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|error| format!("cannot read {}: {error}", agents.display()))?
            .path();
        let Some(stem) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".agent.md"))
        else {
            continue;
        };
        let name = format!("{plugin}:{stem}");
        let description = definition(&name, &read(&path)?, report);
        found.insert(name, description);
    }
    Ok(found)
}

/// Reads the table rows whose first cell names an agent type in backticks. A second row for the
/// same agent is a problem, because the hooks would print both and only one can be right.
fn table(file: &Path, report: &mut Report) -> Result<BTreeMap<String, String>, String> {
    let mut rows = BTreeMap::new();
    for line in read(file)?.lines() {
        let Some((agent, role)) = row(line) else {
            continue;
        };
        if rows.insert(agent.to_owned(), role.to_owned()).is_some() {
            report.problem(
                "repeated",
                agent,
                format!("the routing table lists `{agent}` in more than one row"),
            );
        }
    }
    Ok(rows)
}

fn row(line: &str) -> Option<(&str, &str)> {
    let cells: Vec<&str> = line.trim().strip_prefix('|')?.split('|').collect();
    let agent = cells.first()?.trim().strip_prefix('`')?.strip_suffix('`')?;
    Some((agent, cells.get(1)?.trim()))
}

fn compare(
    defined: &BTreeMap<String, String>,
    listed: &BTreeMap<String, String>,
    report: &mut Report,
) {
    let mut undefined: Vec<&String> = listed
        .keys()
        .filter(|name| !defined.contains_key(*name))
        .collect();
    let unlisted: Vec<&String> = defined
        .keys()
        .filter(|name| !listed.contains_key(*name))
        .collect();
    for name in unlisted {
        let role = &defined[name];
        if let Some(index) = undefined.iter().position(|old| listed[*old] == *role) {
            let old = undefined.remove(index);
            report.problem(
                "renamed",
                name,
                format!("{name} is listed in the routing table as {old}"),
            );
        } else {
            report.problem(
                "added",
                name,
                format!("{name} has no row in the routing table"),
            );
        }
    }
    for name in undefined {
        report.problem(
            "removed",
            name,
            format!("the routing table lists {name}, which has no definition"),
        );
    }
    for (name, role) in defined {
        if listed.get(name).is_some_and(|row| row != role) {
            report.problem(
                "role",
                name,
                format!("the routing table role for {name} differs from its description"),
            );
        }
    }
}

/// Runs one session-start hook from the plugin root and returns its standard output.
fn run_hook(
    program: &str,
    arguments: &[OsString],
    hooks: &Path,
    home: &Path,
) -> Result<String, String> {
    let root = hooks.join("../..");
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(&root)
        .env("COPILOT_HOOK_DIR", hooks)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("COPILOT_HOME", home.join(".copilot"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run {program}: {error}"))?;
    let payload = json!({
        "source": "new",
        "sessionId": "agent-routing",
        "timestamp": 0,
        "cwd": root,
    });
    if let Some(mut input) = child.stdin.take() {
        input
            .write_all(payload.to_string().as_bytes())
            .map_err(|error| format!("cannot write to {program}: {error}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("{program} did not finish: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{program} returned {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|error| format!("{program} printed invalid UTF-8: {error}"))
}

/// Checks one hook's output: a JSON object whose only field is the table as context.
fn hook_output(shell: &'static str, output: &str, expected: &str, report: &mut Report) {
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(output) else {
        report.problem(
            "hook-output",
            shell,
            format!("the {shell} hook printed no JSON object: {output}"),
        );
        return;
    };
    let extra: Vec<&String> = fields
        .keys()
        .filter(|key| *key != "additionalContext")
        .collect();
    if !extra.is_empty() {
        report.problem(
            "hook-output",
            shell,
            format!(
                "the {shell} hook sets {extra:?}; a session-start hook only adds context and \
                 never starts a model turn"
            ),
        );
        return;
    }
    let context = fields
        .get("additionalContext")
        .and_then(Value::as_str)
        .map(|context| context.replace("\r\n", "\n"));
    if context.as_deref() == Some(expected) {
        report.hooks.push(shell);
    } else {
        report.problem(
            "hook-context",
            shell,
            format!("the {shell} hook context differs from the routing table"),
        );
    }
}

/// Runs the PowerShell and shell session-start hooks with a temporary home directory.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn hooks(directory: &Path, table: &Path, report: &mut Report) -> Result<(), String> {
    let file = directory.join("hooks.json");
    let entry = parse(&file)?["hooks"]["sessionStart"]
        .as_array()
        .and_then(|entries| entries.first())
        .cloned()
        .unwrap_or_default();
    let expected = read(table)?;
    let directory = fs::canonicalize(directory)
        .map_err(|error| format!("cannot resolve {}: {error}", directory.display()))?;
    let home = env::temp_dir().join(format!("agent-routing-home-{}", std::process::id()));
    fs::create_dir_all(&home)
        .map_err(|error| format!("cannot create {}: {error}", home.display()))?;
    for (shell, program, flags) in [
        (
            "powershell",
            "pwsh",
            ["-NoProfile", "-NonInteractive", "-Command"].as_slice(),
        ),
        ("bash", "bash", ["-c"].as_slice()),
    ] {
        let Some(command) = entry[shell].as_str() else {
            report.problem(
                "hook",
                shell,
                format!("{} has no sessionStart {shell} command", file.display()),
            );
            continue;
        };
        let mut arguments: Vec<OsString> = flags.iter().map(OsString::from).collect();
        arguments.push(command.into());
        match run_hook(program, &arguments, &directory, &home) {
            Ok(output) => hook_output(shell, &output, &expected, report),
            Err(message) => report.problem("hook", shell, message),
        }
    }
    fs::remove_dir_all(&home).map_err(|error| format!("cannot remove {}: {error}", home.display()))
}

fn check([agents, table_file, hook_directory]: &[PathBuf; 3]) -> Result<Report, String> {
    let mut report = Report::default();
    let defined = definitions(agents, &mut report)?;
    let listed = table(table_file, &mut report)?;
    report.agents = defined.keys().cloned().collect();
    compare(&defined, &listed, &mut report);
    hooks(hook_directory, table_file, &mut report)?;
    Ok(report)
}

fn main() -> ExitCode {
    let (json, success) = match arguments().and_then(|paths| check(&paths)) {
        Ok(report) => (
            json!({
                "agents": report.agents,
                "hooks": report.hooks,
                "problems": report.problems.iter().map(|problem| json!({
                    "kind": problem.kind,
                    "subject": problem.subject,
                    "message": problem.message,
                })).collect::<Vec<_>>(),
            }),
            report.problems.is_empty(),
        ),
        Err(message) => (json!({ "error": message }), false),
    };
    let written = writeln!(io::stdout().lock(), "{json:#}");
    if success && written.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
