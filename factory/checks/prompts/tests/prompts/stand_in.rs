//! Stand-ins for the programs around `prompts`, so tests control what they report.
//!
//! - Linked into a directory on `PATH` as `acceptance`, this binary answers the acceptance check:
//!   it reads `<suite>.stand-in.json`, `{"exit": N, "report": {...}}`, sets the report's
//!   `product` to `--image`, writes it to `--report`, prints it, records the report path in
//!   `<suite>.report-path` and its arguments in `<suite>.args`, and exits with N. Given
//!   `--replay PLAN`, it answers with `<suite>.replay.json` if the test wrote one, or else the
//!   replay fixture, with `product` set to `--image`, keeps the plan in `<suite>.plan.json` and its
//!   arguments in `<suite>.replay-args`, and exits with 0.
//! - Started as `<this binary> dispatch <script> <order>`, it is the runner's dispatch program:
//!   the script maps each step to a list of outputs, and the Nth dispatch of a step writes the
//!   Nth output, or the last one, and reports one unit spent. It appends each order to
//!   `<script>.log`.
//! - Given `copilot <script>` as its last arguments by `copilot-dispatch --copilot <this binary>`,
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
    process::ExitCode,
};

/// Whether this process was started under the name `acceptance`.
pub(crate) fn started_as_acceptance() -> bool {
    env::current_exe()
        .unwrap()
        .file_stem()
        .is_some_and(|stem| stem == "acceptance")
}

/// Installs this binary as the tree's `acceptance` stand-in.
pub(crate) fn install_acceptance(tree: &Tree) {
    tree.install_acceptance(&env::current_exe().unwrap());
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
    fs::write(report_path, report.to_string()).unwrap();
    let record = if replay { "replay-args" } else { "args" };
    if !replay {
        fs::write(format!("{suite}.report-path"), report_path).unwrap();
    }
    fs::write(format!("{suite}.{record}"), json!(args).to_string()).unwrap();
    println!("{report}");
    let mut stderr = std::io::stderr().lock();
    writeln!(stderr, "Run ID: stand-in").unwrap();
    let code = script["exit"].as_u64().unwrap();
    ExitCode::from(u8::try_from(code).unwrap())
}

pub(crate) fn dispatch(script: &str, order: &str) -> ExitCode {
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
    let output = &outputs[earlier.min(outputs.len() - 1)];
    fs::write(order["output"].as_str().unwrap(), output.to_string()).unwrap();
    println!("{}", json!({ "spent": 1 }));
    ExitCode::SUCCESS
}

/// Copilot's part, under `copilot-dispatch`: replies to the work order with the script's entry.
pub(crate) fn copilot(args: &[String], script: &str) -> ExitCode {
    let usage = flag(args, "--usage-output-file");
    let order = std::path::Path::new(usage).with_file_name("order.json");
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
    let entry = &outputs[earlier.min(outputs.len() - 1)];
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
