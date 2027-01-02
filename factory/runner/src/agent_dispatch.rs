//! Runs a work order's agent through an agent program: the Copilot command-line program or
//! Claude Code.
//!
//! `runner run` starts this program with the agent program's name as its first argument and a
//! work order as its last. The program gives the order's prompt to the agent the step names,
//! limits the call to the step's spending reservation, writes the JSON object the agent wrote to
//! `result/result.json` beside the order, or else the one that ends its reply, to the order's
//! output file, keeps the whole reply in `reply.md` beside the order, and reports on standard
//! output, which carries nothing else: `{"started": true}` once the agent program is running,
//! before it can spend, then `{"spending": UNITS}` each time the agent program shows more spent
//! while it works, then `{"blocked": REASON}` when a line of the reply starts with `Blocked:`,
//! with the rest of that line, and then what the call cost as the step's spending. A run is
//! unattended, so no one answers a reply that ends with a question, with or without a result
//! before it. When the order lists route backs in `route_back`, the question routes back: the
//! output is a question result that asks the step owning the answer, and the step runs again
//! once that step answers. Otherwise the reply gives no output, and the call fails as
//! `reply-asks-question` with the question. When the prompt went to a file, the report names
//! the file as `prompt`.
//! An order it refuses before the agent program starts reports
//! `{"started": false, "reason": ...}` instead, so the runner counts no attempt. Every option
//! it doesn't know goes to the agent program unchanged. `--model-for <agent>=<model>` gives one
//! agent its own model in place of any `--model` among those arguments, and
//! `--repair-model <model>` does the same for every repair attempt: an order that repeats its
//! step or carries repair tasks from a failed check.
//!
//! An order with `read_only` runs an agent that only reads and searches files. It can write no
//! result file, so its reply ends with the JSON object. The backend sets everything that limits
//! the agent, so the only arguments for the agent program that such an order accepts are the
//! model and the effort.
//!
//! Each agent program is a [`Backend`], which holds everything that differs from one agent
//! program to the next, and [`BACKENDS`] lists them.
//!
//! ```text
//! agent-dispatch <agent program> [--program <executable>] [--plugin-dir <directory>]
//!                [--cents-per-unit <cents>] [--model-for <agent>=<model>]...
//!                [--repair-model <model>] [<argument for the agent program>...] <work order>
//! agent-dispatch --supports read-only
//! ```
//!
//! The second form starts nothing. It prints `read-only` and exits with 0, so a caller can tell
//! that this program sets the limits of an order with `read_only`. One that doesn't takes
//! `--supports` for an agent program it doesn't know, and exits with 2.
#[path = "agent_dispatch/call.rs"]
mod call;
#[path = "agent_dispatch/claude.rs"]
mod claude;
#[path = "agent_dispatch/copilot.rs"]
mod copilot;
#[path = "agent_dispatch/model.rs"]
mod model;
#[path = "agent_dispatch/reply.rs"]
mod reply;

use model::{model, without_model};
use reply::{RouteBack, blocked, from_file, keep};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode, ExitStatus, Stdio},
    thread,
    time::Duration,
};

const USAGE: &str = "usage: agent-dispatch <agent program> [--program <executable>] \
                     [--plugin-dir <directory>] [--cents-per-unit <cents>] \
                     [--model-for <agent>=<model>]... [--repair-model <model>] \
                     [<argument for the agent program>...] <work order>\n       \
                     agent-dispatch --supports read-only";

/// What `--supports` answers for: an order with `read_only`.
const READ_ONLY: &str = "read-only";

/// What makes an agent program's backend.
type Make = fn() -> Box<dyn Backend>;

/// Each agent program, by the name given as the first argument, with what makes its backend.
const BACKENDS: [(&str, Make); 2] = [
    ("copilot", || Box::new(copilot::Copilot::default())),
    ("claude", || Box::new(claude::Claude::default())),
];

/// What differs from one agent program to the next: how a call to it is made, and where it says
/// what the call spent and what the agent replied.
trait Backend {
    /// The agent program's name in messages.
    fn name(&self) -> &'static str;

    /// The executable to start when `--program` gives none.
    fn program(&self) -> &'static str;

    /// The arguments that run `step`'s agent with its prompt and its spending limit. The caller
    /// adds each directory the agent reaches as `--add-dir`, the model as `--model`, and the
    /// arguments passed on unchanged. Clears what an earlier call left where this one reports.
    fn prepare(&mut self, step: &Step<'_>) -> Result<Prepared, String>;

    /// Changes the environment the agent program starts in. Most agent programs start in this
    /// program's own.
    fn environment(&self, _program: &mut Command) {}

    /// What the call has spent so far, while the agent program works. Most agent programs
    /// don't say.
    fn spending(&mut self) -> Spending {
        Spending::Unknown
    }

    /// The agent's reply in `printed`, what the agent program wrote to standard output, and
    /// why the call failed when the agent program says there that it did. Most agent programs
    /// print the reply and nothing else.
    fn reply(&mut self, printed: &[u8]) -> Result<String, Failed> {
        Ok(String::from_utf8_lossy(printed).into_owned())
    }

    /// The whole reply when `printed`, the reply the agent program printed, can be missing
    /// parts: nothing when it's whole, the reply from elsewhere when the agent program kept it,
    /// and otherwise the reason no one can tell. Most agent programs print the reply whole.
    fn recover(&self, _printed: &str) -> Result<Option<Recorded>, String> {
        Ok(None)
    }

    /// Whether the agent program kept no record that its call started work, which only an agent
    /// program that picks where it keeps such a record, and runs without `--program`, so this program launched it itself, can show.
    /// A call that ended without a usage report and shows this spent nothing.
    fn unstarted(&self, _program_given: bool) -> bool {
        false
    }

    /// What the call spent, in billionths of a cent, or where the agent program left no report
    /// of it.
    fn spent(&self) -> Result<u64, String>;
}

/// One step's call, as every agent program gets it.
struct Step<'a> {
    /// The step's ID.
    name: &'a str,
    /// The agent that carries out the step.
    agent: &'a str,
    /// The step's prompt.
    prompt: &'a str,
    /// The sentences after the prompt that say how the agent returns its result.
    ending: &'a str,
    /// The directory that holds the work order, where the call keeps its files.
    dir: &'a Path,
    /// The factory's plugin directory.
    plugin: &'a Path,
    /// The directory the agent works in.
    work: &'a Path,
    /// The step's spending reservation, in the runner's units.
    reserved: u64,
    /// The most the call may spend, in cents.
    cents: u64,
    /// The arguments passed to the agent program unchanged.
    extra: &'a [String],
    /// Whether the agent only reads and searches files.
    read_only: bool,
}

/// A backend's part of a call.
struct Prepared {
    args: Vec<OsString>,
    /// The file that holds the prompt, when it's too long to give as an argument.
    prompt: Option<PathBuf>,
    /// The file the agent program reads on standard input, when it reads its prompt there.
    input: Option<PathBuf>,
}

/// A call the agent program says failed, with the reply it gave.
struct Failed {
    reply: String,
    why: String,
}

/// What a call has spent so far.
enum Spending {
    /// The agent program doesn't say.
    Unknown,
    /// What the agent program said before no longer holds.
    Withdrawn,
    /// This much, in billionths of a cent.
    Nano(u64),
}

/// The reply an agent program kept, in place of the printed reply that lost part of it, and the
/// note that says why.
struct Recorded {
    reply: String,
    note: String,
}

/// Where the agent writes its result, in a directory of its own beside the work order, so the
/// agent may write there without reaching the rest of the attempt's record.
const RESULT: [&str; 2] = ["result", "result.json"];

/// The sentences after the prompt that say how the agent returns its result. A large result can
/// be lost from the end of a reply, so the agent writes it to `file`; the reply's own ending
/// stays as a fallback for an agent with no tool that writes a file.
fn reply(file: &Path) -> String {
    format!(
        "When you finish, write the JSON object to the file `{}`, and end your reply with a \
         sentence that says you did. If you have no tool that writes a file, end your reply with \
         the JSON object instead, with nothing after it.",
        file.display()
    )
}

/// The sentence that takes [`reply()`]'s place for an agent that only reads.
const REPLY_ONLY: &str = "When you finish, end your reply with the JSON object, with nothing \
                          after it.";

/// The options for the agent program that an order with `read_only` accepts, which every agent
/// program knows. Each takes a value.
const CHOICES: [&str; 2] = ["--model", "--effort"];

/// The variables that hold a GitHub token other than an agent program's own. An agent that only
/// reads needs none of them, so its call starts without them.
const GITHUB: [&str; 4] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
];

/// A cent in the billionths that backends report spending in.
const NANO: u64 = 1_000_000_000;

/// How often the call asks what the agent program has spent while it works.
const TICK: Duration = Duration::from_millis(500);

/// The exit code for a work order this program refuses before calling the agent program.
const REFUSED: u8 = 2;

struct Options {
    /// The agent program's name in messages.
    name: &'static str,
    /// The executable to start.
    program: String,
    /// Whether `--program` gave the executable, so this program didn't launch the default.
    program_given: bool,
    plugin: PathBuf,
    /// The cents one unit of the runner's budget stands for.
    per_unit: u64,
    /// Each agent's own model, by the agent's name in lower case.
    models: BTreeMap<String, String>,
    /// The model for every repair attempt, in place of the agent's usual model.
    repair: Option<String>,
    /// The arguments passed to the agent program unchanged.
    extra: Vec<String>,
    order: PathBuf,
}

/// A call to the agent program, ready to start.
struct Call {
    args: Vec<OsString>,
    /// The file the agent program reads on standard input, if any.
    input: Option<PathBuf>,
    /// Where the agent's whole reply is kept.
    reply: PathBuf,
    /// Where the agent writes its result, unless it only reads.
    result: Option<PathBuf>,
    /// Where the agent's result goes.
    output: PathBuf,
    /// The step's spending reservation, in the runner's units.
    reserved: u64,
    /// The file that holds the prompt, when it's too long to give as an argument.
    prompt: Option<PathBuf>,
    /// The step's route backs, where a question its agent asks goes.
    routes: Vec<RouteBack>,
    /// Whether the agent only reads and searches files.
    read_only: bool,
}

/// Says on standard output that orders with `read_only` are supported.
fn say_read_only() -> ExitCode {
    match writeln!(io::stdout().lock(), "{READ_ONLY}") {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// Reports what the call spent, and the file that holds its prompt when it has one.
fn report_spent(spent: u64, prompt: Option<&Path>) {
    match prompt {
        Some(prompt) => report(&json!({ "spent": spent, "prompt": prompt })),
        None => report(&json!({ "spent": spent })),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args == ["--supports", READ_ONLY] {
        return say_read_only();
    }
    let (mut backend, options) = match options(args) {
        Ok(options) => options,
        Err(error) => return refuse(&error),
    };
    let call = match call(backend.as_mut(), &options) {
        Ok(call) => call,
        Err(error) => return refuse(&error),
    };
    if let Some(result) = &call.result
        && let Err(error) = remove_earlier(result)
    {
        return refuse(&error);
    }
    let started = match start(backend.as_ref(), &options.program, &call) {
        Ok(started) => started,
        Err(error) => return refuse(&error),
    };
    // The agent program can spend from here on, so the runner counts this attempt whatever
    // follows.
    report(&json!({ "started": true }));
    let (status, stdout) = match watch(started, backend.as_mut(), options.per_unit) {
        Ok(called) => called,
        Err(error) => {
            warn(&format!(
                "lost `{}` while it ran: {error}, so the call reports the step's whole \
                 reservation",
                options.program
            ));
            report(&json!({ "spent": call.reserved }));
            return ExitCode::FAILURE;
        }
    };
    // A printed reply that can be missing parts can parse without being whole, so it gives the
    // step nothing unless the agent program shows it whole or kept the whole reply elsewhere.
    let (mut reply, mut failure) = match backend.reply(&stdout) {
        Ok(reply) => (reply, None),
        Err(failed) => (failed.reply, Some(failed.why)),
    };
    // A result in the file the agent wrote doesn't depend on the rest of the reply, so a reply
    // that lost parts or ends in a cut-off result doesn't fail the attempt. A question that ends
    // the reply still decides, as `keep` says, so a question that only the recovered reply holds
    // counts when the agent program kept that reply. Otherwise the file stands.
    // When the agent program says the call failed, its reason stands, whatever the file holds.
    let mut written = None;
    if status.success()
        && failure.is_none()
        && let Some(result) = &call.result
    {
        match from_file(result) {
            Ok(found) => written = found,
            Err(error) => failure = Some(error),
        }
    }
    if status.success() && failure.is_none() {
        match backend.recover(&reply) {
            Ok(None) => {}
            Ok(Some(recorded)) => {
                warn(&recorded.note);
                reply = recorded.reply;
            }
            Err(incomplete) if written.is_some() => {
                warn(&format!(
                    "{incomplete}; the result file stands, but a question that ends the agent's \
                     reply may be missing"
                ));
            }
            Err(incomplete) => failure = Some(incomplete),
        }
    }
    // Standard output carries only the report the runner trusts, so the reply goes to a file.
    if let Err(error) = fs::write(&call.reply, reply.as_bytes()) {
        warn(&format!(
            "cannot keep the agent's reply in `{}`: {error}",
            call.reply.display()
        ));
    }
    if status.success() && failure.is_none() {
        failure = keep(&reply, written.as_deref(), &call.output, &call.routes).err();
    }
    if status.success() {
        report_blocked(&reply);
    }
    let spent = if !status.success()
        && backend.spent().is_err()
        && backend.unstarted(options.program_given)
    {
        warn(&format!(
            "{} started no session and exited with {status}, so the call is charged nothing",
            backend.name()
        ));
        0
    } else {
        charged(backend.as_ref(), options.per_unit, call.reserved)
    };
    report_spent(spent, call.prompt.as_deref());
    if let Some(failure) = failure {
        warn(&format!(
            "{failure}; the whole reply is in `{}`",
            call.reply.display()
        ));
        return ExitCode::FAILURE;
    }
    status
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .map_or(ExitCode::FAILURE, ExitCode::from)
}

/// Removes the result file `result` that an earlier call left, which would pass for this call's
/// result.
fn remove_earlier(result: &Path) -> Result<(), String> {
    match fs::remove_file(result) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(format!(
            "cannot remove the earlier result `{}`: {error}",
            result.display()
        )),
        _ => Ok(()),
    }
}

/// Passes on why the reply says the agent is blocked, when it does.
fn report_blocked(reply: &str) {
    if let Some(reason) = blocked(reply) {
        report(&json!({ "blocked": reason }));
    }
}

/// What the call is charged, in the runner's units: what the backend says it spent, or the
/// step's whole reservation of `reserved` units when the backend can't say.
fn charged(backend: &dyn Backend, per_unit: u64, reserved: u64) -> u64 {
    match backend.spent() {
        Ok(nano) => units(nano, per_unit),
        Err(missing) => {
            warn(&format!(
                "{missing}, so the call reports the step's whole reservation"
            ));
            reserved
        }
    }
}

/// Starts `program` for `call`, with the prompt on standard input when the agent program reads
/// it there.
fn start(backend: &dyn Backend, program: &str, call: &Call) -> Result<Child, String> {
    let input = match &call.input {
        Some(file) => fs::File::open(file)
            .map(Stdio::from)
            .map_err(|error| format!("cannot read `{}`: {error}", file.display()))?,
        None => Stdio::null(),
    };
    let mut command = Command::new(program);
    command
        .args(&call.args)
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    if call.read_only {
        for token in GITHUB {
            command.env_remove(token);
        }
    }
    backend.environment(&mut command);
    command
        .spawn()
        .map_err(|error| format!("cannot start `{program}`: {error}"))
}

/// Reads the agent program and this program's options. The first argument names the agent
/// program, the last is the work order, and the first argument between them that isn't one of
/// this program's options starts the arguments passed to the agent program.
fn options(mut args: Vec<String>) -> Result<(Box<dyn Backend>, Options), String> {
    if args.is_empty() {
        return Err(USAGE.to_owned());
    }
    let given = args.remove(0);
    let Some((_, make)) = BACKENDS.iter().find(|(name, _)| *name == given) else {
        let known: Vec<&str> = BACKENDS.iter().map(|(name, _)| *name).collect();
        return Err(format!(
            "`{given}` isn't an agent program this program knows; give one of: {}\n{USAGE}",
            known.join(", ")
        ));
    };
    let backend = make();
    let order = args
        .pop()
        .filter(|order| !order.starts_with('-'))
        .ok_or_else(|| USAGE.to_owned())?;
    let mut options = Options {
        name: backend.name(),
        program: backend.program().to_owned(),
        program_given: false,
        plugin: PathBuf::from("factory"),
        per_unit: 10,
        models: BTreeMap::new(),
        repair: None,
        extra: Vec::new(),
        order: PathBuf::from(order),
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--program" => {
                options.program = value(&mut args, &arg)?;
                options.program_given = true;
            }
            "--plugin-dir" => options.plugin = PathBuf::from(value(&mut args, &arg)?),
            "--cents-per-unit" => {
                options.per_unit = value(&mut args, &arg)?
                    .parse()
                    .ok()
                    .filter(|cents| *cents > 0)
                    .ok_or("--cents-per-unit needs a whole number above 0")?;
            }
            "--model-for" => {
                let pair = value(&mut args, &arg)?;
                let (agent, model) = pair
                    .split_once('=')
                    .filter(|(agent, model)| !agent.is_empty() && !model.is_empty())
                    .ok_or_else(|| format!("--model-for needs <agent>=<model>, not `{pair}`"))?;
                options
                    .models
                    .insert(agent.to_lowercase(), model.to_owned());
            }
            "--repair-model" => options.repair = Some(value(&mut args, &arg)?),
            _ => {
                options.extra.push(arg);
                options.extra.extend(args);
                break;
            }
        }
    }
    Ok((backend, options))
}

fn value(args: &mut impl Iterator<Item = String>, option: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("{option} needs a value\n{USAGE}"))
}

/// Reads `path`, or says why it can't be read.
fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("cannot read `{}`: {error}", path.display()))
}

/// The call for the work order: its agent, prompt, spending limit, and files.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn call(backend: &mut dyn Backend, options: &Options) -> Result<Call, String> {
    let order: Value = serde_json::from_slice(&read(&options.order)?)
        .map_err(|error| format!("the work order isn't JSON: {error}"))?;
    let field = |name: &str| {
        order[name]
            .as_str()
            .ok_or_else(|| format!("the work order has no `{name}`"))
    };
    let step = field("step")?;
    let agent = field("agent")?;
    let Some(prompt) = order["prompt"].as_str() else {
        return Err(format!(
            "step `{step}` has no prompt to give its agent; the runner looks for its template \
             in `factory/prompts/<workflow>/<step>.md` under the working directory, named for \
             the workflow that defines the step"
        ));
    };
    let prompt = String::from_utf8(read(Path::new(prompt))?)
        .map_err(|error| format!("the prompt isn't UTF-8: {error}"))?;
    let output = PathBuf::from(field("output")?);
    let reserved = order["reserved"]
        .as_u64()
        .ok_or("the work order has no spending reservation")?;
    let cents = reserved
        .checked_mul(options.per_unit)
        .ok_or("the step's spending limit is too large")?;
    let current = env::current_dir()
        .map_err(|error| format!("cannot read the working directory: {error}"))?;
    let dir = current.join(options.order.parent().unwrap_or(Path::new(".")));
    let read_only = order["read_only"].as_bool().unwrap_or_default();
    if read_only {
        only_choices(step, &options.extra)?;
    }
    let result = if read_only {
        None
    } else {
        Some(result_file(&dir)?)
    };
    let ending = result
        .as_deref()
        .map_or_else(|| REPLY_ONLY.to_owned(), reply);
    let prepared = backend.prepare(&Step {
        name: step,
        agent,
        prompt: prompt.trim_end(),
        ending: &ending,
        dir: &dir,
        plugin: &current.join(&options.plugin),
        work: &current,
        reserved,
        cents,
        extra: &options.extra,
        read_only,
    })?;
    let mut args = prepared.args;
    for added in readable(&order, prepared.prompt.as_deref(), result.as_deref()) {
        args.extend(["--add-dir".into(), added.into()]);
    }
    match model(options, &order, step, agent) {
        Some(model) => {
            args.push("--model".into());
            args.push(model.into());
            args.extend(without_model(&options.extra).map(OsString::from));
        }
        None => args.extend(options.extra.iter().map(OsString::from)),
    }
    Ok(Call {
        args,
        input: prepared.input,
        result,
        reply: dir.join("reply.md"),
        output,
        reserved,
        prompt: prepared.prompt,
        routes: routes(&order),
        read_only,
    })
}

/// Refuses the arguments for the agent program that `step`, whose agent only reads, doesn't
/// accept: every argument that isn't one of [`CHOICES`] with its value.
fn only_choices(step: &str, extra: &[String]) -> Result<(), String> {
    let mut args = extra.iter();
    while let Some(arg) = args.next() {
        let accepted = match arg.split_once('=') {
            Some((option, _)) => CHOICES.contains(&option),
            None => {
                CHOICES.contains(&arg.as_str())
                    && args.next().is_some_and(|value| !value.starts_with('-'))
            }
        };
        if !accepted {
            return Err(format!(
                "remove `{arg}`: the agent of step `{step}` only reads and searches files, and \
                 `agent-dispatch` sets what it may use. The step accepts only {} for the agent \
                 program, each with a value",
                CHOICES.map(|option| format!("`{option}`")).join(" and ")
            ));
        }
    }
    Ok(())
}

/// The work order's route backs, each a step that answers and the output pointer that asks it.
fn routes(order: &Value) -> Vec<RouteBack> {
    let routes = order["route_back"].as_array().into_iter().flatten();
    routes
        .filter_map(|route| {
            Some(RouteBack {
                to: route["to"].as_str()?.to_owned(),
                when: route["when"].as_str()?.to_owned(),
            })
        })
        .collect()
}

/// The file the agent writes its result to for the attempt in `dir`, in a directory made for it.
fn result_file(dir: &Path) -> Result<PathBuf, String> {
    let made = dir.join(RESULT[0]);
    fs::create_dir_all(&made).map_err(|error| {
        format!(
            "cannot make `{}` for the agent's result: {error}",
            made.display()
        )
    })?;
    Ok(made.join(RESULT[1]))
}

/// The directories the agent reaches beyond the working directory: those it reads, the one that
/// holds the prompt file, when there is one, and the one it writes its result in, if it does.
fn readable(order: &Value, prompt: Option<&Path>, result: Option<&Path>) -> BTreeSet<PathBuf> {
    let mut dirs = reachable(order);
    dirs.extend(prompt.and_then(Path::parent).map(Path::to_path_buf));
    dirs.extend(result.and_then(Path::parent).map(Path::to_path_buf));
    dirs
}

/// The directories the agent reads beyond the working directory: each input directory, or the
/// directory holding each input file, and the same for each artifact a repair task names. The
/// prompt gives a repair task's artifacts by path, and the output a failed check rejected holds
/// detail the check's quoted findings leave out, such as the repairs an evaluation wrote.
fn reachable(order: &Value) -> BTreeSet<PathBuf> {
    let inputs = order["inputs"].as_object().into_iter().flatten();
    let inputs = inputs.map(|(_, path)| path);
    let repairs = order["repairs"].as_array().into_iter().flatten();
    let artifacts = repairs.flat_map(|repair| repair["artifacts"].as_array().into_iter().flatten());
    let mut dirs: BTreeSet<PathBuf> = inputs
        .chain(artifacts)
        .filter_map(Value::as_str)
        .map(Path::new)
        .filter_map(|path| {
            if path.is_dir() {
                Some(path)
            } else {
                path.parent()
            }
        })
        .map(Path::to_path_buf)
        .collect();
    dirs.retain(|dir| !dir.as_os_str().is_empty());
    dirs
}

/// Billionths of a cent in the runner's units, rounded up.
fn units(nano: u64, per_unit: u64) -> u64 {
    nano.div_ceil(NANO.saturating_mul(per_unit))
}

/// Waits for the agent program to exit and returns its exit status and what it printed. While
/// it works, reports `{"spending": UNITS}` each time the backend shows more units spent, so a
/// call stopped before the agent program reports its spending still says what it spent.
fn watch(
    mut program: Child,
    backend: &mut dyn Backend,
    per_unit: u64,
) -> io::Result<(ExitStatus, Vec<u8>)> {
    let stdout = program.stdout.take();
    // The agent program can print more than a pipe holds before it exits, so a thread reads
    // the reply.
    let reader = thread::spawn(move || {
        let mut reply = Vec::new();
        if let Some(mut stdout) = stdout {
            stdout.read_to_end(&mut reply)?;
        }
        Ok::<_, io::Error>(reply)
    });
    let mut reported = 0;
    let status = loop {
        if let Some(status) = program.try_wait()? {
            break status;
        }
        match backend.spending() {
            Spending::Nano(nano) => {
                let spending = units(nano, per_unit);
                if spending > reported {
                    reported = spending;
                    report(&json!({ "spending": spending }));
                }
            }
            // What the backend said is withdrawn, so the call is charged as if it had reported
            // no spending.
            Spending::Withdrawn => {
                if reported > 0 {
                    report(&json!({ "spending": null }));
                }
            }
            Spending::Unknown => {}
        }
        thread::sleep(TICK);
    };
    let reply = reader
        .join()
        .map_err(|_panic| io::Error::other("the thread that read the reply failed"))??;
    Ok((status, reply))
}

/// Writes one line of the report the runner reads on standard output.
fn report(report: &Value) {
    let mut stdout = io::stdout().lock();
    let _ = writeln!(stdout, "{report}");
    let _ = stdout.flush();
}

/// Refuses the work order before the agent program starts. The report says the work never started, and
/// why, so the runner releases the reservation and counts no attempt.
fn refuse(error: &str) -> ExitCode {
    warn(error);
    report(&json!({ "started": false, "reason": error }));
    ExitCode::from(REFUSED)
}

fn warn(message: &str) {
    let _ = writeln!(io::stderr().lock(), "agent-dispatch: {message}");
}

/// A failing check's output on one line, cut to its first 400 characters.
fn brief(actual: &str) -> String {
    let line = actual.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(400) {
        Some((at, _)) => format!("{}...", &line[..at]),
        None => line,
    }
}
