//! Stand-ins for the programs around `prompts`, so tests control what they report.
//!
//! - Linked into a directory on `PATH` as `acceptance`, this binary answers the acceptance check:
//!   it reads `<suite>.stand-in.json`, `{"exit": N, "report": {...}}`, sets the report's
//!   `product` to `--image`, writes it to `--report`, prints it, records the report path in
//!   `<suite>.report-path` and its arguments in `<suite>.args`, and exits with N. With
//!   `"raw": TEXT` it writes TEXT as the report instead, with `"write": false` it writes no
//!   report, and with `"abort": true` it aborts instead of exiting. When the test wrote
//!   `<suite>.provision-log`, it keeps that text beside the report as the build image's
//!   provisioning log, names it on standard error as `Provisioning log: PATH`, and names it in the
//!   report's `provision_log`, as the check does; when the test also wrote
//!   `<suite>.provision-fails`, it exits 2 after naming the log, before any report. Given
//!   `--replay PLAN`, it answers with `<suite>.replay.json` if the test wrote one, or else the
//!   replay fixture, with `product` set to `--image`, keeps the plan in `<suite>.plan.json` and its
//!   arguments in `<suite>.replay-args`, and exits with 0.
//! - Linked into a directory on `PATH` as `cargo`, this binary records each command, with the
//!   directory it runs in, in `cargo.log` beside itself, and the `RUSTUP_TOOLCHAIN` it was given,
//!   or `unset`, in `cargo.toolchain.log`, then runs it with the Cargo that built the tests, so
//!   `cargo xtask deny` is the shipped task.
//! - Linked into a directory on `PATH` as `git`, this binary runs the Git that follows it on `PATH`
//!   with the same arguments, except that a clone of the official repository's address clones the
//!   repository that `git.official` beside it names. It records the arguments of each clone in
//!   `git.clones`. The check itself has no way to choose another repository.
//! - Started as `<this binary> dispatch <script> <order>`, it is the runner's dispatch program:
//!   the script maps each step to a list of outputs, and the Nth dispatch of a step writes the
//!   Nth output, or the last one, and reports one unit spent. It appends each order to
//!   `<script>.log`.
//! - Started as `<this binary> dispatch-list <script> <order>`, it is the same dispatch program
//!   with an agent that follows the discovery prompt: it runs the `prompts --provided-operations`
//!   command the prompt gives, if any, and records each operation it lists as a dependency of
//!   discovery's output, taking its method, path, and source from the scope.
//! - Given `copilot <script>` as its last arguments by `agent-dispatch copilot --program <this binary>`,
//!   it is Copilot: it reads the work order beside its `--usage-output-file`, appends the order to
//!   `<script>.log`, and replies with the step's next entry in the script as the dispatch
//!   stand-in picks one. A string entry is the whole reply; any other entry is the JSON result
//!   that ends the reply. It reports one AI credit spent.
use crate::support::{Tree, fixture};
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    process::{Command, ExitCode},
};

/// Whether this process was started under the name `acceptance`.
pub(crate) fn started_as_acceptance() -> bool {
    env::current_exe()
        .unwrap()
        .file_stem()
        .is_some_and(|stem| stem == "acceptance")
}

/// Whether this process was started under the name `cargo` from the directory
/// [`install_cargo`] links it into, not as the stand-in engine's host cargo.
pub(crate) fn started_as_cargo() -> bool {
    let exe = env::current_exe().unwrap();
    exe.file_stem().is_some_and(|stem| stem == "cargo")
        && !exe
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|dir| dir.to_string_lossy().ends_with("-engine"))
}

/// The address of the official repository, which the update check clones.
pub(crate) const OFFICIAL: &str = "https://github.com/Azure/double";

/// Whether this process was started under the name `git`.
pub(crate) fn started_as_git() -> bool {
    env::current_exe()
        .unwrap()
        .file_stem()
        .is_some_and(|stem| stem == "git")
}

/// Installs this binary as the tree's `git` stand-in.
pub(crate) fn install_git(tree: &Tree) {
    tree.install_tool(&env::current_exe().unwrap(), "git");
}

/// Makes the tree's `git` stand-in clone `repository` for the official one.
pub(crate) fn serve_official(tree: &Tree, repository: &str) {
    fs::write(tree.tool_dir().unwrap().join("git.official"), repository).unwrap();
}

/// The arguments of each clone the tree's `git` stand-in ran, one line each.
pub(crate) fn git_clones(tree: &Tree) -> Vec<String> {
    let log = tree.tool_dir().unwrap().join("git.clones");
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Runs the Git after this binary on `PATH`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub(crate) fn git() -> ExitCode {
    let exe = env::current_exe().unwrap();
    let dir = exe.parent().unwrap();
    let mut args: Vec<_> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "clone") {
        let shown: Vec<_> = args.iter().map(|arg| arg.to_string_lossy()).collect();
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("git.clones"))
            .unwrap();
        writeln!(log, "{}", shown.join(" ")).unwrap();
        for arg in &mut args {
            if arg == OFFICIAL {
                *arg = fs::read_to_string(dir.join("git.official")).unwrap().into();
            }
        }
    }
    let path = env::var_os("PATH").unwrap();
    // Paths are resolved first, so a link to this directory never makes the stand-in run itself.
    let own = dir.canonicalize().unwrap();
    let rest = env::split_paths(&path)
        .filter(|entry| entry.canonicalize().map_or(true, |entry| entry != own));
    let status = Command::new("git")
        .args(args)
        .env("PATH", env::join_paths(rest).unwrap())
        .status()
        .unwrap();
    ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1))
}

/// Installs this binary as the tree's `cargo` stand-in.
pub(crate) fn install_cargo(tree: &Tree) {
    tree.install_tool(&env::current_exe().unwrap(), "cargo");
}

/// The commands the tree's `cargo` stand-in ran, one line each: the arguments, then the
/// directory.
pub(crate) fn cargo_calls(tree: &Tree) -> Vec<String> {
    let log = tree.tool_dir().unwrap().join("cargo.log");
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The `RUSTUP_TOOLCHAIN` each command the tree's `cargo` stand-in ran was given, or `unset`, in
/// the order of [`cargo_calls`].
pub(crate) fn cargo_toolchains(tree: &Tree) -> Vec<String> {
    let log = tree.tool_dir().unwrap().join("cargo.toolchain.log");
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Records the command in `cargo.log` beside this binary, and its toolchain in
/// `cargo.toolchain.log`, and runs it with the Cargo that built the tests.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub(crate) fn cargo() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let log = env::current_exe().unwrap().with_file_name("cargo.log");
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .unwrap();
    writeln!(
        file,
        "{} in {}",
        args.join(" "),
        env::current_dir().unwrap().display()
    )
    .unwrap();
    drop(file);
    let toolchain = env::var("RUSTUP_TOOLCHAIN").unwrap_or_else(|_| "unset".to_owned());
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(
            env::current_exe()
                .unwrap()
                .with_file_name("cargo.toolchain.log"),
        )
        .unwrap();
    writeln!(file, "{toolchain}").unwrap();
    drop(file);
    let status = Command::new(env!("CARGO"))
        .args(&args)
        .env("CARGO", env!("CARGO"))
        .status()
        .unwrap_or_else(|error| panic!("{args:?} doesn't start: {error}"));
    ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1))
}

/// Installs this binary as the tree's `acceptance` stand-in.
pub(crate) fn install_acceptance(tree: &Tree) {
    tree.install_acceptance(&env::current_exe().unwrap());
}

/// The provisioning log the acceptance stand-in named on standard error, in `stderr`.
pub(crate) fn provisioning_log(stderr: &str) -> &str {
    stderr
        .lines()
        .find_map(|line| line.strip_prefix("Provisioning log: "))
        .unwrap_or_else(|| panic!("no provisioning log on standard error: {stderr}"))
}

fn flag<'a>(args: &'a [String], name: &str) -> &'a str {
    let at = args.iter().position(|arg| arg == name).unwrap();
    &args[at + 1]
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub(crate) fn acceptance() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let (image, suite, report_path) = (
        flag(&args, "--image"),
        flag(&args, "--suite"),
        flag(&args, "--report"),
    );
    let replay = args.iter().any(|arg| arg == "--replay");
    let script: Value = if replay {
        fs::copy(flag(&args, "--replay"), format!("{suite}.plan.json")).unwrap();
        let report = fs::read(format!("{suite}.replay.json")).map_or_else(
            |_| fixture("replay-demonstrations"),
            |text| serde_json::from_slice(&text).unwrap(),
        );
        json!({ "exit": 0, "report": report })
    } else {
        serde_json::from_slice(&fs::read(format!("{suite}.stand-in.json")).unwrap()).unwrap()
    };
    let mut report = script["report"].clone();
    report["product"] = json!(image);
    if let Ok(text) = fs::read_to_string(format!("{suite}.provision-log")) {
        let log = Path::new(&report_path).with_file_name("provision-stand-in.log");
        fs::write(&log, text).unwrap();
        let mut stderr = std::io::stderr().lock();
        writeln!(stderr, "Provisioning log: {}", log.display()).unwrap();
        if Path::new(&format!("{suite}.provision-fails")).exists() {
            return ExitCode::from(2);
        }
        report["provision_log"] = json!(log);
    }
    if let Some(raw) = script["raw"].as_str() {
        fs::write(report_path, raw).unwrap();
    } else if script["write"] != false {
        fs::write(report_path, report.to_string()).unwrap();
    }
    let record = if replay { "replay-args" } else { "args" };
    if !replay {
        fs::write(format!("{suite}.report-path"), report_path).unwrap();
    }
    fs::write(format!("{suite}.{record}"), json!(args).to_string()).unwrap();
    println!("{report}");
    let mut stderr = std::io::stderr().lock();
    writeln!(stderr, "Run ID: stand-in").unwrap();
    if script["abort"] == true {
        std::process::abort();
    }
    let code = script["exit"].as_u64().unwrap();
    ExitCode::from(u8::try_from(code).unwrap())
}

/// The `NAME: provided by SHORT` lines the prompt's `prompts --provided-operations` command prints,
/// or none when the prompt gives no such command.
fn listed(prompt: &str) -> Vec<(String, String)> {
    let Some(start) = prompt.find("`prompts --provided-operations") else {
        return Vec::new();
    };
    let command = &prompt[start + 1..];
    let command = &command[..command.find('`').unwrap()];
    let mut words = command.split_whitespace();
    let out = Command::new(words.next().unwrap())
        .args(words)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.rsplit_once(": provided by "))
        .map(|(name, short)| (name.to_owned(), short.to_owned()))
        .collect()
}

/// Records each listed operation as a dependency in `output`, as the scope gives it.
fn follow_list(order: &Value, output: &mut Value) {
    let prompt = fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap();
    let scope: Value = serde_json::from_slice(
        &fs::read(order["inputs"]["select-scope"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    let mut dependencies = Vec::new();
    for (name, short) in listed(&prompt) {
        let operation = scope["operations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|operation| operation["name"] == name.as_str())
            .unwrap();
        dependencies.push(json!({
            "name": name,
            "method": operation["method"],
            "path": operation["path"],
            "provided_by": short,
            "purpose": "Answers the request the service sends for this operation",
            "sources": [operation["source"]["location"]]
        }));
    }
    output["service"] = scope["service"].clone();
    output["dependencies"] = Value::Array(dependencies);
}

/// Cites each client run output a fixture places under `runs/<name>/client-view/` under `run`
/// instead, so the client test and every result that repeats its files cite the same ones.
fn move_client_runs(value: &mut Value, run: &str) {
    match value {
        Value::String(path) => {
            let parts: Vec<&str> = path.splitn(4, '/').collect();
            if let ["runs", _, "client-view", rest] = parts[..] {
                *path = format!("{run}client-view/{rest}");
            }
        }
        Value::Array(entries) => entries
            .iter_mut()
            .for_each(|entry| move_client_runs(entry, run)),
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|entry| move_client_runs(entry, run)),
        _ => {}
    }
}

/// The evaluating agent's and the client test's part: writes, under the order's run, each file
/// the scripted evaluation or client test cites, and cites it there.
pub(crate) fn retain_evidence(order: &Value, output: &mut Value) {
    let (Some(output_path), Some(run)) = (order["output"].as_str(), order["run"].as_str()) else {
        return;
    };
    let Some(state) = Path::new(output_path)
        .ancestors()
        .find(|dir| dir.ends_with("runs"))
        .and_then(Path::parent)
        .map(Path::to_path_buf)
    else {
        return;
    };
    let run = format!("runs/{run}/");
    move_client_runs(output, &run);
    let step = order["step"].as_str().unwrap_or_default();
    if step == "test-client-view" || step.ends_with("/test-client-view") {
        // The report the run-client-tests step kept is the runner's, not the agent's to write.
        let report = format!("{run}client-view/client-tests.json");
        for entry in output["scenarios"].as_array().into_iter().flatten() {
            let cited = entry["artifact"].as_str().unwrap_or_default();
            if cited == report {
                continue;
            }
            let file = state.join(cited);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "{}").unwrap();
        }
    }
    if step != "check-and-repair" || !output.is_object() {
        return;
    }
    let write = |cited: &mut Value| {
        if let Some(path) = cited.as_str() {
            let path = path.replacen("runs/check/", &run, 1);
            let file = state.join(&path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "{}").unwrap();
            *cited = Value::String(path);
        }
    };
    if let Some(scenarios) = output["scenarios"].as_array_mut() {
        for entry in scenarios {
            write(&mut entry["artifact"]);
        }
    }
    write(&mut output["package"]["record"]);
}

pub(crate) fn dispatch(script: &str, order: &str, follows_list: bool) -> ExitCode {
    let order: Value = serde_json::from_slice(&fs::read(order).unwrap()).unwrap();
    let step = order["step"].as_str().unwrap().to_owned();
    let log = format!("{script}.log");
    let earlier = fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .filter(|line| serde_json::from_str::<Value>(line).unwrap()["step"] == step.as_str())
        .count();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .unwrap();
    writeln!(file, "{order}").unwrap();
    drop(file);
    let script: Value = serde_json::from_slice(&fs::read(script).unwrap()).unwrap();
    let outputs = script[&step].as_array().unwrap();
    let mut output = outputs[earlier.min(outputs.len() - 1)].clone();
    if follows_list && step == "discover-behavior" {
        follow_list(&order, &mut output);
    }
    retain_evidence(&order, &mut output);
    fs::write(order["output"].as_str().unwrap(), output.to_string()).unwrap();
    println!("{}", json!({ "spent": 1 }));
    ExitCode::SUCCESS
}

/// Copilot's part, under `agent-dispatch`: replies to the work order with the script's entry.
pub(crate) fn copilot(args: &[String], script: &str) -> ExitCode {
    let usage = flag(args, "--usage-output-file");
    let order = Path::new(usage).with_file_name("order.json");
    let order: Value = serde_json::from_slice(&fs::read(order).unwrap()).unwrap();
    let step = order["step"].as_str().unwrap().to_owned();
    let log = format!("{script}.log");
    let earlier = fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .filter(|line| serde_json::from_str::<Value>(line).unwrap()["step"] == step.as_str())
        .count();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .unwrap();
    writeln!(file, "{order}").unwrap();
    drop(file);
    let script: Value = serde_json::from_slice(&fs::read(script).unwrap()).unwrap();
    let outputs = script[&step].as_array().unwrap();
    let mut entry = outputs[earlier.min(outputs.len() - 1)].clone();
    retain_evidence(&order, &mut entry);
    let reply = entry
        .as_str()
        .map_or_else(|| format!("```json\n{entry}\n```\n"), str::to_owned);
    fs::write(
        usage,
        json!({ "totalNanoAiu": 1_000_000_000_u64 }).to_string(),
    )
    .unwrap();
    print!("{reply}");
    ExitCode::SUCCESS
}
