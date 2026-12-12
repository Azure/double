//! Run the agent-routing check against the plugin and against changed copies of it.

use serde_json::Value;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const AGENTS: [&str; 10] = [
    "avery", "dana", "ellis", "iris", "linden", "marin", "noor", "quinn", "rowan", "sage",
];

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

/// Copies the plugin manifest and Copilot components into a directory owned by this test run.
fn fixture(name: &str) -> PathBuf {
    let root = plugin()
        .join("../target/agent-routing-tests")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("cannot create the fixture root");
    fs::copy(plugin().join("plugin.json"), root.join("plugin.json"))
        .expect("cannot copy factory/plugin.json");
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
    let message = report.json["problems"][0]["message"].to_string();
    assert!(message.contains("azure-double:linden"), "{message}");
}

#[test]
fn hooks_emit_table() {
    let report = check(&plugin());
    assert_eq!(
        report.json["hooks"],
        serde_json::json!(["powershell", "bash"])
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
    let report = check(&unbounded);
    assert!(!report.success, "unbounded tools passed: {}", report.json);
    let mut tools = report.subjects("tools");
    tools.sort();
    assert_eq!(
        tools,
        [
            "azure-double:quinn",
            "azure-double:rowan",
            "azure-double:sage"
        ]
    );
    assert_eq!(report.subjects("field"), ["azure-double:ellis"]);
}
