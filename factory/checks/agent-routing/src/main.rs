//! Compare factory agent definitions with the routing table and the Claude Code manifest, and run
//! the session-start hooks.
//!
//! The check prints one JSON report and exits nonzero when it finds a problem.

use factory_runner::agent;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

const USAGE: &str = "usage: agent-routing --agents <directory> --table <file> --hooks <directory>";

/// The most characters of a hook's output that Claude Code puts in a session's context. It
/// replaces longer output with the start of it and a file name.
const CLAUDE_CONTEXT: usize = 10_000;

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

/// Checks the front matter of the definition in `STEM.agent.md` with the runner's reader and
/// returns its description. Claude Code names an agent by its `name` and ignores the names of
/// Copilot's tool groups, so the definition must set the one and grant none of the others.
fn definition(name: &str, stem: &str, text: &str, report: &mut Report) -> String {
    let definition = agent::read(name, text);
    if definition.name != stem {
        report.problem("name", name, format!("{name} must set name: {stem}"));
    }
    if !definition.groups.is_empty() {
        report.problem(
            "tools",
            name,
            format!(
                "{name} grants {}, which Claude Code doesn't know; grant tools from {}",
                definition.groups.join(", "),
                agent::TOOLS.join(", ")
            ),
        );
    }
    for problem in definition.problems {
        report.problem(problem.kind, name, problem.message);
    }
    definition.description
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
        let description = definition(&name, stem, &read(&path)?, report);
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

/// Runs one session-start hook from the plugin directory `root`, with `variable` set as its
/// agent program sets it, and returns its standard output.
fn run_hook(
    program: &str,
    arguments: &[OsString],
    root: &Path,
    variable: (&str, &Path),
    home: &Path,
) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(root)
        .env(variable.0, variable.1)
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

/// Runs Copilot's PowerShell and shell session-start hooks with the home directory `home`.
fn hooks(directory: &Path, table: &Path, home: &Path, report: &mut Report) -> Result<(), String> {
    let file = directory.join("hooks.json");
    let entry = parse(&file)?["hooks"]["sessionStart"]
        .as_array()
        .and_then(|entries| entries.first())
        .cloned()
        .unwrap_or_default();
    let expected = read(table)?;
    let directory = fs::canonicalize(directory)
        .map_err(|error| format!("cannot resolve {}: {error}", directory.display()))?;
    let root = directory.join("../..");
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
        match run_hook(
            program,
            &arguments,
            &root,
            ("COPILOT_HOOK_DIR", &directory),
            home,
        ) {
            Ok(output) => hook_output(shell, &output, &expected, report),
            Err(message) => report.problem("hook", shell, message),
        }
    }
    Ok(())
}

/// Checks the Claude Code manifest against the plugin's own: the same name and version, a list
/// of every definition in `defined`, and one session-start hook that prints the table, which
/// Claude Code adds to the session's context as is. The hook may set only a command and a
/// timeout, because a field such as `matcher` or `async` can keep the table out of a new session.
/// The timeout must be a whole number of seconds above zero, the unit Claude Code reads it in.
fn claude(
    agents: &Path,
    defined: &BTreeMap<String, String>,
    table: &Path,
    home: &Path,
    report: &mut Report,
) -> Result<(), String> {
    let root = std::path::absolute(agents.join("../.."))
        .map_err(|error| format!("cannot resolve {}: {error}", agents.display()))?;
    let plugin = parse(&root.join("plugin.json"))?;
    let manifest = parse(&root.join(".claude-plugin/plugin.json"))?;
    for field in ["name", "version"] {
        if manifest[field] != plugin[field] {
            report.problem(
                "claude-manifest",
                field,
                format!(
                    "the Claude Code manifest's {field} is {}, and plugin.json's is {}",
                    manifest[field], plugin[field]
                ),
            );
        }
    }
    let listed: BTreeSet<&str> = manifest["agents"]
        .as_array()
        .map(|files| files.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let files: BTreeSet<String> = defined
        .keys()
        .filter_map(|name| name.split_once(':'))
        .map(|(_, stem)| format!("./com.github.copilot/agents/{stem}.agent.md"))
        .collect();
    let files: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    for file in files.symmetric_difference(&listed) {
        let message = if listed.contains(file) {
            format!("the Claude Code manifest lists {file}, which is no definition")
        } else {
            format!("the Claude Code manifest doesn't list {file}")
        };
        report.problem("claude-manifest", file, message);
    }
    let groups = &manifest["hooks"]["SessionStart"];
    let hook = &groups[0]["hooks"][0];
    let Some(command) = hook["command"].as_str() else {
        report.problem(
            "hook",
            "claude",
            "the Claude Code manifest has no SessionStart command".to_owned(),
        );
        return Ok(());
    };
    let timeout = &hook["timeout"];
    if timeout.as_u64().is_none_or(|seconds| seconds == 0) {
        let set = hook.get("timeout").map_or_else(
            || "no timeout".to_owned(),
            |value| format!("timeout {value}"),
        );
        report.problem(
            "hook",
            "claude",
            format!(
                "the Claude Code SessionStart hook sets {set}; its timeout must be a whole \
                 number of seconds above zero"
            ),
        );
        return Ok(());
    }
    let plain = json!([{
        "hooks": [{ "type": "command", "command": command, "timeout": timeout }]
    }]);
    if *groups != plain {
        report.problem(
            "hook",
            "claude",
            "the Claude Code manifest's SessionStart must be one command hook that sets only a \
             command and a timeout, so that every new session waits for the table"
                .to_owned(),
        );
        return Ok(());
    }
    let arguments = ["-c".into(), command.into()];
    let expected = read(table)?;
    match run_hook(
        "bash",
        &arguments,
        &root,
        ("CLAUDE_PLUGIN_ROOT", &root),
        home,
    ) {
        Ok(output) if output.replace("\r\n", "\n") != expected => report.problem(
            "hook-context",
            "claude",
            "the Claude Code hook's output differs from the routing table".to_owned(),
        ),
        Ok(output) if output.chars().count() > CLAUDE_CONTEXT => report.problem(
            "hook-context",
            "claude",
            format!("Claude Code cuts a hook's output at {CLAUDE_CONTEXT} characters"),
        ),
        Ok(_) => report.hooks.push("claude"),
        Err(message) => report.problem("hook", "claude", message),
    }
    Ok(())
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn check([agents, table_file, hook_directory]: &[PathBuf; 3]) -> Result<Report, String> {
    let mut report = Report::default();
    let defined = definitions(agents, &mut report)?;
    let listed = table(table_file, &mut report)?;
    report.agents = defined.keys().cloned().collect();
    compare(&defined, &listed, &mut report);
    let home = env::temp_dir().join(format!("agent-routing-home-{}", std::process::id()));
    fs::create_dir_all(&home)
        .map_err(|error| format!("cannot create {}: {error}", home.display()))?;
    hooks(hook_directory, table_file, &home, &mut report)?;
    claude(agents, &defined, table_file, &home, &mut report)?;
    fs::remove_dir_all(&home)
        .map_err(|error| format!("cannot remove {}: {error}", home.display()))?;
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
