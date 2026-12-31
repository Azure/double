//! Run the agent-routing check against the plugin and against changed copies of it.

use serde_json::Value;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Output;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const AGENTS: [&str; 11] = [
    "avery", "dana", "ellis", "iris", "linden", "marin", "noor", "quinn", "river", "rowan", "sage",
];

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn plugin() -> PathBuf {
    env::current_dir()
        .expect("cannot resolve the test directory")
        .ancestors()
        .nth(2)
        .expect("Cargo runs the routing tests from factory/checks/agent-routing")
        .to_owned()
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("cannot create a fixture directory");
    for entry in fs::read_dir(from).expect("cannot read a plugin directory") {
        let entry = entry.expect("cannot read a plugin directory entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("cannot copy a plugin file");
        }
    }
}

/// Copies the plugin manifests and Copilot components into a directory owned by this test run.
fn fixture(name: &str) -> PathBuf {
    let root = plugin()
        .join("../target/agent-routing-tests")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("cannot create the fixture root");
    fs::copy(plugin().join("plugin.json"), root.join("plugin.json"))
        .expect("cannot copy factory/plugin.json");
    copy_dir(
        &plugin().join(".claude-plugin"),
        &root.join(".claude-plugin"),
    );
    copy_dir(
        &plugin().join("com.github.copilot"),
        &root.join("com.github.copilot"),
    );
    root
}

struct Report {
    success: bool,
    json: Value,
}

impl Report {
    fn subjects(&self, kind: &str) -> Vec<String> {
        self.json["problems"]
            .as_array()
            .expect("the report lists problems")
            .iter()
            .filter(|problem| problem["kind"] == kind)
            .map(|problem| problem["subject"].as_str().unwrap_or_default().to_owned())
            .collect()
    }
}

fn check(root: &Path) -> Report {
    let copilot = root.join("com.github.copilot");
    let output = Command::new(env!("CARGO_BIN_EXE_agent-routing"))
        .arg("--agents")
        .arg(copilot.join("agents"))
        .arg("--table")
        .arg(copilot.join("hooks/routing.md"))
        .arg("--hooks")
        .arg(copilot.join("hooks"))
        .output()
        .expect("cannot start agent-routing");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "agent-routing printed no JSON report ({error}): {stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    Report {
        success: output.status.success(),
        json,
    }
}

fn agents_file(root: &Path, name: &str) -> PathBuf {
    root.join("com.github.copilot/agents")
        .join(format!("{name}.agent.md"))
}

#[test]
fn routing_table_matches_definitions() {
    let report = check(&plugin());
    assert!(report.success, "{}", report.json);
    let listed: Vec<String> = AGENTS
        .iter()
        .map(|name| format!("azure-double:{name}"))
        .collect();
    assert_eq!(report.json["agents"], serde_json::json!(listed));
    assert_eq!(report.json["problems"], serde_json::json!([]));
}

#[test]
fn routing_detects_add_remove_rename() {
    let added = fixture("added");
    fs::copy(agents_file(&added, "linden"), agents_file(&added, "morrow"))
        .expect("cannot add an agent");
    let report = check(&added);
    assert!(!report.success, "an added agent passed: {}", report.json);
    assert_eq!(report.subjects("added"), ["azure-double:morrow"]);

    let removed = fixture("removed");
    fs::remove_file(agents_file(&removed, "quinn")).expect("cannot remove an agent");
    let report = check(&removed);
    assert!(!report.success, "a removed agent passed: {}", report.json);
    assert_eq!(report.subjects("removed"), ["azure-double:quinn"]);

    let renamed = fixture("renamed");
    fs::rename(
        agents_file(&renamed, "linden"),
        agents_file(&renamed, "lindon"),
    )
    .expect("cannot rename an agent");
    let report = check(&renamed);
    assert!(!report.success, "a renamed agent passed: {}", report.json);
    assert_eq!(report.subjects("renamed"), ["azure-double:lindon"]);
    assert!(report.subjects("added").is_empty() && report.subjects("removed").is_empty());
    let problems = report.json["problems"].as_array().expect("problems");
    let renamed = problems.iter().find(|problem| problem["kind"] == "renamed");
    let message = renamed.expect("a renamed agent")["message"].to_string();
    assert!(message.contains("azure-double:linden"), "{message}");
}

#[test]
fn routing_detects_an_agent_listed_twice() {
    let repeated = fixture("repeated");
    let table = repeated.join("com.github.copilot/hooks/routing.md");
    let mut text = fs::read_to_string(&table).expect("cannot read the routing table");
    text.push_str("| `azure-double:avery` | Reviews something else. |\n");
    fs::write(&table, text).expect("cannot repeat a row");
    let report = check(&repeated);
    assert!(!report.success, "a repeated row passed: {}", report.json);
    assert_eq!(report.subjects("repeated"), ["azure-double:avery"]);
}

#[test]
fn hooks_emit_table() {
    let report = check(&plugin());
    assert_eq!(
        report.json["hooks"],
        serde_json::json!(["powershell", "bash", "claude"])
    );
    assert!(
        report.subjects("hook-context").is_empty(),
        "{}",
        report.json
    );

    let stale = fixture("stale");
    fs::write(
        stale.join("com.github.copilot/hooks/session-start.sh"),
        "cat >/dev/null\nprintf '%s' '{\"additionalContext\":\"| Agent | Role |\"}'\n",
    )
    .expect("cannot replace the shell hook");
    let report = check(&stale);
    assert!(!report.success, "a stale hook passed: {}", report.json);
    assert_eq!(report.subjects("hook-context"), ["bash"]);
}

/// Claude Code reads its own manifest, so an agent, name, version, or hook that differs there
/// would give its sessions another plugin than Copilot's.
#[test]
fn claude_manifest_matches_the_plugin() {
    let root = fixture("claude-manifest");
    let file = root.join(".claude-plugin/plugin.json");
    let text = fs::read_to_string(&file).expect("cannot read the Claude Code manifest");
    let mut manifest: Value = serde_json::from_str(&text).expect("the manifest is not JSON");
    manifest["version"] = "9.9.9".into();
    manifest["agents"][0] = "./com.github.copilot/agents/nobody.agent.md".into();
    manifest["hooks"]["SessionStart"][0]["hooks"][0]["command"] = "echo other".into();
    fs::write(&file, manifest.to_string()).expect("cannot change the Claude Code manifest");
    let report = check(&root);
    assert!(!report.success, "a stale manifest passed: {}", report.json);
    assert_eq!(
        report.subjects("claude-manifest"),
        [
            "version",
            "./com.github.copilot/agents/avery.agent.md",
            "./com.github.copilot/agents/nobody.agent.md"
        ]
    );
    assert_eq!(report.subjects("hook-context"), ["claude"]);
}

/// A new Claude Code session could start without the table with each of these hooks.
#[test]
fn claude_hook_applies_to_every_new_session() {
    let root = fixture("claude-hook");
    let file = root.join(".claude-plugin/plugin.json");
    let text = fs::read_to_string(&file).expect("cannot read the Claude Code manifest");
    let original: Value = serde_json::from_str(&text).expect("the manifest is not JSON");
    let group = "/hooks/SessionStart/0";
    let hook = "/hooks/SessionStart/0/hooks/0";
    for (place, field, value) in [
        (group, "matcher", Value::from("resume")),
        (hook, "async", true.into()),
        (hook, "type", "prompt".into()),
    ] {
        let mut manifest = original.clone();
        manifest
            .pointer_mut(place)
            .expect("the manifest has a session-start hook")[field] = value;
        fs::write(&file, manifest.to_string()).expect("cannot change the Claude Code manifest");
        let report = check(&root);
        assert!(!report.success, "{field} passed: {}", report.json);
        assert_eq!(report.subjects("hook"), ["claude"], "{field}");
    }
    for timeout in [
        Value::from("30"),
        Value::Null,
        0.into(),
        (-1).into(),
        1.5.into(),
    ] {
        let mut manifest = original.clone();
        manifest
            .pointer_mut(hook)
            .expect("the manifest has a session-start hook")["timeout"] = timeout.clone();
        fs::write(&file, manifest.to_string()).expect("cannot change the Claude Code manifest");
        let report = check(&root);
        assert!(!report.success, "timeout {timeout} passed: {}", report.json);
        assert_eq!(report.subjects("hook"), ["claude"], "timeout {timeout}");
        let hooks = report.json["hooks"]
            .as_array()
            .expect("the report lists hooks");
        assert!(
            !hooks.contains(&Value::from("claude")),
            "the hook ran with timeout {timeout}: {}",
            report.json
        );
        let message = claude_hook_message(&report);
        assert!(
            message.contains("whole number of seconds above zero"),
            "timeout {timeout}: {message}"
        );
    }
    let mut manifest = original.clone();
    manifest
        .pointer_mut(hook)
        .and_then(Value::as_object_mut)
        .expect("the manifest has a session-start hook")
        .remove("timeout");
    fs::write(&file, manifest.to_string()).expect("cannot change the Claude Code manifest");
    let report = check(&root);
    assert!(
        !report.success,
        "a hook without a timeout passed: {}",
        report.json
    );
    assert_eq!(report.subjects("hook"), ["claude"], "no timeout");
    assert_eq!(
        claude_hook_message(&report),
        "the Claude Code SessionStart hook sets no timeout; its timeout must be a whole number \
         of seconds above zero"
    );
}

fn claude_hook_message(report: &Report) -> String {
    report.json["problems"]
        .as_array()
        .expect("the report lists problems")
        .iter()
        .find(|problem| problem["kind"] == "hook" && problem["subject"] == "claude")
        .and_then(|problem| problem["message"].as_str())
        .expect("a problem with the Claude Code hook")
        .to_owned()
}

/// Copilot CLI and Claude Code each read their own copy of the marketplace.
#[test]
fn marketplaces_are_the_same() {
    let [copilot, claude] = [".github/plugin", ".claude-plugin"].map(|directory| {
        let file = plugin().join("..").join(directory).join("marketplace.json");
        let text = fs::read_to_string(file).expect("cannot read a marketplace");
        serde_json::from_str::<Value>(&text).expect("a marketplace is not JSON")
    });
    assert_eq!(copilot, claude);
}

#[test]
fn hooks_start_no_model_turn() {
    let prompting = fixture("prompting");
    fs::write(
        prompting.join("com.github.copilot/hooks/session-start.ps1"),
        "$null = [Console]::In.ReadToEnd()\n$table = [IO.File]::ReadAllText((Join-Path $env:COPILOT_HOOK_DIR 'routing.md'))\n@{ additionalContext = $table; prompt = 'Start the factory.' } | ConvertTo-Json -Compress\n",
    )
    .expect("cannot replace the PowerShell hook");
    let report = check(&prompting);
    assert!(!report.success, "a prompting hook passed: {}", report.json);
    assert!(
        report
            .subjects("hook-output")
            .contains(&"powershell".to_owned()),
        "{}",
        report.json
    );
}

/// Runs the shell hook of the plugin copy in `root` the way `hooks.json` declares it, with a
/// `PATH` that holds only `sh`, `cat`, and `dirname`, as on Azure Linux images, which have no awk.
#[cfg(unix)]
fn run_shell_hook(root: &Path) -> Output {
    let hooks = root.join("com.github.copilot/hooks");
    let declared: Value = serde_json::from_str(
        &fs::read_to_string(hooks.join("hooks.json")).expect("cannot read hooks.json"),
    )
    .expect("hooks.json is not JSON");
    let command = declared["hooks"]["sessionStart"][0]["bash"]
        .as_str()
        .expect("no bash hook");
    let found = Command::new("bash")
        .args(["-c", "command -v bash sh cat dirname"])
        .output()
        .expect("cannot start bash");
    let found = String::from_utf8(found.stdout).expect("bash printed invalid UTF-8");
    let paths: Vec<&str> = found.lines().collect();
    assert_eq!(
        paths.len(),
        4,
        "bash, sh, cat, or dirname is missing: {found}"
    );
    let bin = root.join("bin");
    fs::create_dir_all(&bin).expect("cannot create the tool directory");
    for (tool, path) in ["sh", "cat", "dirname"].iter().zip(&paths[1..]) {
        std::os::unix::fs::symlink(path, bin.join(tool)).expect("cannot link a tool");
    }
    Command::new(paths[0])
        .args(["-c", command])
        .current_dir(root)
        .env_clear()
        .env("PATH", &bin)
        .env("COPILOT_HOOK_DIR", &hooks)
        .stdin(Stdio::null())
        .output()
        .expect("cannot start the shell hook")
}

/// Expects the shell hook to print a routing table with a backslash, quotes, a tab, and a carriage
/// return as one JSON string, byte for byte, without awk.
#[cfg(unix)]
#[test]
fn shell_hook_runs_without_awk() {
    let root = fixture("no-awk");
    let hooks = root.join("com.github.copilot/hooks");
    let mut table = fs::read_to_string(hooks.join("routing.md")).expect("cannot read routing.md");
    table.push_str("| `a\\b` | \"Quoted\"\tand tabbed. |\r\n");
    fs::write(hooks.join("routing.md"), &table).expect("cannot rewrite routing.md");
    let output = run_shell_hook(&root);
    let _ = fs::remove_dir_all(&root);
    let expected = format!(
        "{{\"additionalContext\":{}}}\n",
        serde_json::to_string(&table.replace("\r\n", "\n"))
            .expect("cannot encode the routing table")
    );
    assert_eq!(
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned()
        ),
        (Some(0), expected, String::new())
    );
}

/// Expects the shell hook to fail without a response when the routing table is missing, so
/// Copilot logs the failure. A successful response with empty context would hide it.
#[cfg(unix)]
#[test]
fn shell_hook_fails_without_a_routing_table() {
    let root = fixture("no-table");
    fs::remove_file(root.join("com.github.copilot/hooks/routing.md"))
        .expect("cannot remove routing.md");
    let output = run_shell_hook(&root);
    let _ = fs::remove_dir_all(&root);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        (output.status.success(), output.stdout.as_slice()),
        (false, &b""[..]),
        "{stderr}"
    );
    assert!(stderr.contains("routing.md"), "{stderr}");
}

/// Adds `tool` to the end of the definition's tool grant.
fn grant(file: &Path, tool: &str) {
    let definition = fs::read_to_string(file).expect("cannot read an agent definition");
    let granted: Vec<String> = definition
        .lines()
        .map(|line| match line.strip_prefix("tools: [") {
            Some(list) => format!("tools: [{}, {tool}]", list.trim_end_matches(']')),
            None => line.to_owned(),
        })
        .collect();
    fs::write(file, granted.join("\n") + "\n").expect("cannot rewrite an agent definition");
}

#[test]
fn agent_tools_are_declared() {
    let unbounded = fixture("unbounded");
    let rowan = agents_file(&unbounded, "rowan");
    let definition = fs::read_to_string(&rowan).expect("cannot read rowan.agent.md");
    let without_tools: Vec<&str> = definition
        .lines()
        .filter(|line| !line.starts_with("tools:"))
        .collect();
    fs::write(&rowan, without_tools.join("\n") + "\n").expect("cannot rewrite rowan.agent.md");
    let ellis = agents_file(&unbounded, "ellis");
    let definition = fs::read_to_string(&ellis).expect("cannot read ellis.agent.md");
    fs::write(
        &ellis,
        definition.replacen("---\n", "---\nmcp-servers: {}\n", 1),
    )
    .expect("cannot rewrite ellis.agent.md");
    grant(&agents_file(&unbounded, "sage"), "\"undeclared-server/*\"");
    grant(&agents_file(&unbounded, "quinn"), "github");
    grant(&agents_file(&unbounded, "noor"), "search");
    let iris = agents_file(&unbounded, "iris");
    let definition = fs::read_to_string(&iris).expect("cannot read iris.agent.md");
    fs::write(&iris, definition.replacen("name: iris\n", "", 1))
        .expect("cannot rewrite iris.agent.md");
    let report = check(&unbounded);
    assert!(!report.success, "unbounded tools passed: {}", report.json);
    let mut tools = report.subjects("tools");
    tools.sort();
    assert_eq!(
        tools,
        [
            "azure-double:noor",
            "azure-double:quinn",
            "azure-double:rowan",
            "azure-double:sage"
        ]
    );
    assert_eq!(report.subjects("field"), ["azure-double:ellis"]);
    assert_eq!(report.subjects("name"), ["azure-double:iris"]);
}

/// How many sessions the concurrent-start test opens at once: twice the 12 that, together, made
/// a 10-second limit stop the PowerShell hook before it answered.
const SESSIONS_STARTING_TOGETHER: usize = 24;

/// Starts the session-start hook the way Copilot does on this system, `bash` on macOS and Linux
/// and PowerShell on Windows, as many times at once as `SESSIONS_STARTING_TOGETHER`. Each must
/// print the routing table before the limit in `hooks.json` stops it.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "The limit in hooks.json bounds real hook processes, and P7 allows real elapsed time for \
              process timeouts."
)]
fn hooks_answer_within_their_limit_when_sessions_start_together() {
    let hooks = plugin().join("com.github.copilot/hooks");
    let declared: Value = serde_json::from_str(
        &fs::read_to_string(hooks.join("hooks.json")).expect("cannot read hooks.json"),
    )
    .expect("hooks.json is not JSON");
    let hook = &declared["hooks"]["sessionStart"][0];
    let limit = Duration::from_secs(hook["timeoutSec"].as_u64().unwrap_or(30));
    let (program, flags, command): (&str, &[&str], &str) = if cfg!(windows) {
        (
            "pwsh",
            &["-NoProfile", "-NoLogo", "-Command"],
            hook["powershell"].as_str().expect("no PowerShell hook"),
        )
    } else {
        (
            "bash",
            &["-c"],
            hook["bash"].as_str().expect("no bash hook"),
        )
    };
    let started = Instant::now();
    let children: Vec<_> = (0..SESSIONS_STARTING_TOGETHER)
        .map(|_| {
            Command::new(program)
                .args(flags)
                .arg(command)
                .current_dir(plugin())
                .env("COPILOT_HOOK_DIR", &hooks)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap_or_else(|error| panic!("cannot start {program}: {error}"))
        })
        .collect();
    let answers: Vec<String> = children
        .into_iter()
        .map(|child| {
            let output = child.wait_with_output().expect("cannot wait for a hook");
            let elapsed = started.elapsed();
            let stdout = String::from_utf8_lossy(&output.stdout);
            let context = serde_json::from_str::<Value>(&stdout)
                .ok()
                .and_then(|answer| answer["additionalContext"].as_str().map(str::to_owned));
            match context {
                Some(table) if output.status.success() && elapsed < limit => {
                    let routes_every_agent = AGENTS
                        .iter()
                        .all(|agent| table.contains(&format!("azure-double:{agent}")));
                    if routes_every_agent {
                        "routing table".to_owned()
                    } else {
                        format!("a table without every agent: {table}")
                    }
                }
                _ => format!(
                    "{} after {elapsed:?} (limit {limit:?}): {stdout}{}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr)
                ),
            }
        })
        .collect();
    assert_eq!(
        answers,
        vec!["routing table"; SESSIONS_STARTING_TOGETHER],
        "{SESSIONS_STARTING_TOGETHER} hooks started together"
    );
}
