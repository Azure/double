//! Runs a work order's agent through the Copilot command-line program.
//!
//! `runner run` starts this program with a work order as its last argument. The program gives
//! the order's prompt to the plugin agent the step names, limits the call to the step's
//! spending reservation, writes the JSON object that ends the agent's reply to the order's
//! output file, keeps the whole reply in `reply.md` beside the order, and reports the AI credits
//! the call used as the step's spending, which is all it writes to standard output. A prompt too
//! long for a command line goes to `prompt/prompt.md` beside the order, which the agent may read,
//! and Copilot gets a short prompt that points to it; the report then names the file as
//! `prompt`. An order it
//! refuses before Copilot starts reports `{"started": false, "reason": ...}` instead, so the
//! runner counts no attempt. Every option
//! it doesn't know goes to Copilot unchanged. `--model-for <agent>=<model>` gives one agent its
//! own model in place of any `--model` among those arguments, and `--repair-model <model>`
//! does the same for every repair attempt: an order that repeats its step or carries repair
//! tasks from a failed check.
//!
//! ```text
//! copilot-dispatch [--copilot <program>] [--plugin-dir <directory>]
//!                  [--credits-per-unit <credits>] [--model-for <agent>=<model>]...
//!                  [--repair-model <model>] [<Copilot argument>...] <work order>
//! ```
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

const USAGE: &str = "usage: copilot-dispatch [--copilot <program>] [--plugin-dir <directory>] \
                     [--credits-per-unit <credits>] [--model-for <agent>=<model>]... \
                     [--repair-model <model>] [<Copilot argument>...] <work order>";

/// The sentence after the prompt that says how the agent returns its result. Agents return
/// results rather than write files, and some have no tool that writes one.
const REPLY: &str = "When you finish, end your reply with the JSON object, with nothing after it.";

/// The longest prompt, in characters, given to Copilot as an argument. Windows limits a whole
/// command line to 32,767 UTF-16 units, quoting can double an argument's length, and the other
/// arguments need room, so a longer prompt goes to a file.
const INLINE: usize = 12_000;

/// Copilot reports AI credits in billionths.
const NANO: u64 = 1_000_000_000;

/// The exit code for a work order this program refuses before calling Copilot.
const REFUSED: u8 = 2;

/// The smallest `--max-ai-credits` Copilot accepts. Version 1.0.125 refuses a lower limit with
/// "Use at least 30 AI credits." and does no work.
const MINIMUM: u64 = 30;

struct Options {
    copilot: String,
    plugin: PathBuf,
    /// The AI credits one unit of the runner's budget stands for.
    per_unit: u64,
    /// Each agent's own model, by the agent's name in lower case.
    models: BTreeMap<String, String>,
    /// The model for every repair attempt, in place of the agent's usual model.
    repair: Option<String>,
    /// The arguments passed to Copilot unchanged.
    extra: Vec<String>,
    order: PathBuf,
}

/// A Copilot call, ready to start.
struct Call {
    args: Vec<OsString>,
    usage: PathBuf,
    /// Where the agent's whole reply is kept.
    reply: PathBuf,
    /// Where the agent's result goes.
    output: PathBuf,
    /// The step's spending reservation, in the runner's units.
    reserved: u64,
    /// The file that holds the prompt, when it's too long to give as an argument.
    prompt: Option<PathBuf>,
}

fn main() -> ExitCode {
    let options = match options(env::args().skip(1).collect()) {
        Ok(options) => options,
        Err(error) => return refuse(&error),
    };
    let call = match call(&options) {
        Ok(call) => call,
        Err(error) => return refuse(&error),
    };
    // A usage file left from an earlier call would report someone else's spending.
    let _ = fs::remove_file(&call.usage);
    let called = Command::new(&options.copilot)
        .args(&call.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output();
    let called = match called {
        Ok(called) => called,
        Err(error) => return refuse(&format!("cannot start `{}`: {error}", options.copilot)),
    };
    let reply = String::from_utf8_lossy(&called.stdout);
    // Standard output carries only the report the runner trusts, so the reply goes to a file.
    if let Err(error) = fs::write(&call.reply, reply.as_bytes()) {
        warn(&format!(
            "cannot keep the agent's reply in `{}`: {error}",
            call.reply.display()
        ));
    }
    let failure = if called.status.success() {
        keep(&reply, &call.output).err()
    } else {
        None
    };
    let spent = spent(&call.usage, options.per_unit).unwrap_or_else(|| {
        warn(&format!(
            "Copilot reported no AI credits in `{}`, so the call reports the step's whole \
             reservation",
            call.usage.display()
        ));
        call.reserved
    });
    match &call.prompt {
        Some(prompt) => report(&json!({ "spent": spent, "prompt": prompt })),
        None => report(&json!({ "spent": spent })),
    }
    if let Some(failure) = failure {
        warn(&format!(
            "{failure}; the whole reply is in `{}`",
            call.reply.display()
        ));
        return ExitCode::FAILURE;
    }
    called
        .status
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .map_or(ExitCode::FAILURE, ExitCode::from)
}

/// Reads this program's options. The last argument is the work order, and the first argument
/// that isn't one of this program's options starts the arguments passed to Copilot.
fn options(mut args: Vec<String>) -> Result<Options, String> {
    let order = args
        .pop()
        .filter(|order| !order.starts_with('-'))
        .ok_or_else(|| USAGE.to_owned())?;
    let mut options = Options {
        copilot: "copilot".to_owned(),
        plugin: PathBuf::from("factory"),
        per_unit: 1,
        models: BTreeMap::new(),
        repair: None,
        extra: Vec::new(),
        order: PathBuf::from(order),
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--copilot" => options.copilot = value(&mut args, &arg)?,
            "--plugin-dir" => options.plugin = PathBuf::from(value(&mut args, &arg)?),
            "--credits-per-unit" => {
                options.per_unit = value(&mut args, &arg)?
                    .parse()
                    .ok()
                    .filter(|credits| *credits > 0)
                    .ok_or("--credits-per-unit needs a whole number above 0")?;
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
    Ok(options)
}

fn value(args: &mut impl Iterator<Item = String>, option: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("{option} needs a value\n{USAGE}"))
}

/// The Copilot call for the work order: its agent, prompt, spending limit, files, and logs.
fn call(options: &Options) -> Result<Call, String> {
    let read = |path: &Path| {
        fs::read(path).map_err(|error| format!("cannot read `{}`: {error}", path.display()))
    };
    let order: Value = serde_json::from_slice(&read(&options.order)?)
        .map_err(|error| format!("the work order isn't JSON: {error}"))?;
    let field = |name: &str| {
        order[name]
            .as_str()
            .ok_or_else(|| format!("the work order has no `{name}`"))
    };
    let step = field("step")?;
    if let Some(workflow) = order["workflow"].as_str() {
        return Err(format!(
            "step `{step}` runs workflow `{workflow}`; copilot-dispatch runs only agent steps, \
             so the step needs a dispatch program that runs workflows"
        ));
    }
    let agent = field("agent")?;
    let Some(prompt) = order["prompt"].as_str() else {
        return Err(format!(
            "step `{step}` has no prompt to give its agent; the runner looks for its template \
             in `factory/prompts/<workflow>/{step}.md` under the working directory"
        ));
    };
    let prompt = String::from_utf8(read(Path::new(prompt))?)
        .map_err(|error| format!("the prompt isn't UTF-8: {error}"))?;
    let output = PathBuf::from(field("output")?);
    let reserved = order["reserved"]
        .as_u64()
        .ok_or("the work order has no spending reservation")?;
    let credits = reserved
        .checked_mul(options.per_unit)
        .ok_or("the step's spending limit is too large")?;
    if credits < MINIMUM {
        let fix = if reserved == 0 {
            String::new()
        } else {
            format!("set --credits-per-unit {} or ", MINIMUM.div_ceil(reserved))
        };
        return Err(format!(
            "step `{step}` may spend {credits} AI credits, and Copilot needs a limit of at least \
             {MINIMUM}; {fix}raise the step's spending limit"
        ));
    }
    let current = env::current_dir()
        .map_err(|error| format!("cannot read the working directory: {error}"))?;
    let plugin = current.join(&options.plugin);
    let manifest: Value = serde_json::from_slice(&read(&plugin.join("plugin.json"))?)
        .map_err(|error| format!("the plugin manifest isn't JSON: {error}"))?;
    let name = manifest["name"]
        .as_str()
        .ok_or("the plugin manifest has no `name`")?;
    let dir = current.join(options.order.parent().unwrap_or(Path::new(".")));
    let usage = dir.join("usage.json");
    let (prompt, file) = given(&format!("{}\n\n{REPLY}", prompt.trim_end()), &dir)?;

    let mut args: Vec<OsString> = vec![
        "-p".into(),
        prompt.into(),
        "--agent".into(),
        format!("{name}:{}", agent.to_lowercase()).into(),
        "--plugin-dir".into(),
        plugin.into(),
        "--no-ask-user".into(),
        "-s".into(),
        "--max-ai-credits".into(),
        credits.to_string().into(),
        "--usage-output-file".into(),
        usage.clone().into(),
        "--log-dir".into(),
        dir.join("copilot-logs").into(),
    ];
    let file_dir = file
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf);
    for added in reachable(&order).into_iter().chain(file_dir) {
        args.push("--add-dir".into());
        args.push(added.into());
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
        usage,
        reply: dir.join("reply.md"),
        output,
        reserved,
        prompt: file,
    })
}

/// The prompt to give Copilot as an argument: `prompt` itself, or, when it's longer than
/// `INLINE`, a short prompt that points to `prompt/prompt.md` in `dir`, which holds it, with that
/// file.
fn given(prompt: &str, dir: &Path) -> Result<(String, Option<PathBuf>), String> {
    if prompt.chars().count() <= INLINE {
        return Ok((prompt.to_owned(), None));
    }
    let file = dir.join("prompt").join("prompt.md");
    file.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&file, prompt))
        .map_err(|error| format!("cannot write the prompt to `{}`: {error}", file.display()))?;
    let pointer = format!(
        "Your instructions are too long for a command line, so they are in the file `{}`. \
         Read that whole file first, and follow it as your prompt.\n\n{REPLY}",
        file.display()
    );
    Ok((pointer, Some(file)))
}

/// The directories the agent reads beyond the working directory: each input directory, or the
/// directory holding each input file.
fn reachable(order: &Value) -> BTreeSet<PathBuf> {
    let inputs = order["inputs"].as_object().into_iter().flatten();
    let inputs = inputs.filter_map(|(_, path)| path.as_str()).map(Path::new);
    let mut dirs: BTreeSet<PathBuf> = inputs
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

/// The reason this program gives when the agent's reply has no result it can keep.
const NOT_JSON: &str = "reply-not-json";

/// Writes the JSON object that ends the agent's reply to `output`, as the agent wrote it.
fn keep(reply: &str, output: &Path) -> Result<(), String> {
    let object =
        result(reply).map_err(|why| format!("{NOT_JSON}: {why}, so the step has no output"))?;
    fs::write(output, format!("{object}\n"))
        .map_err(|error| format!("cannot write `{}`: {error}", output.display()))
}

/// The JSON object that ends the reply: the value that starts at its last top-level `{`, such
/// as the result after an agent's working notes, or inside a fenced block. When that value
/// doesn't parse, or the object found is followed by the rest of a larger value, the error says
/// where, rather than letting an object nested inside it stand in for the result.
fn result(reply: &str) -> Result<&str, String> {
    let start = outermost(reply).ok_or("the agent's reply has no JSON object")?;
    let text = &reply[start..];
    let mut values = serde_json::Deserializer::from_str(text).into_iter::<Value>();
    match values.next() {
        Some(Ok(Value::Object(_))) => {
            let end = values.byte_offset();
            let after = text[end..].trim_start();
            if after.starts_with([',', ']', '}']) {
                let (line, column) = place(reply, reply.len() - after.len());
                return Err(format!(
                    "the JSON object that starts at line {} is followed by `{}` at line {line}, \
                     column {column}, so it is part of a larger value that doesn't parse",
                    place(reply, start).0,
                    &after[..1]
                ));
            }
            Ok(&text[..end])
        }
        Some(Err(error)) => {
            let (line, column) = place(reply, start);
            let (line, column) = match error.line() {
                1 => (line, column + error.column() - 1),
                more => (line + more - 1, error.column()),
            };
            let error = error.to_string();
            let message = error
                .rsplit_once(" at line ")
                .map_or(&*error, |(message, _)| message);
            let quoted = reply.lines().nth(line - 1).map_or(String::new(), |text| {
                format!(
                    ": `{}`",
                    brief(text.trim()).chars().take(120).collect::<String>()
                )
            });
            Err(format!(
                "the JSON at the end of the reply doesn't parse: {message} at line {line}, \
                 column {column}{quoted}"
            ))
        }
        _ => Err("the agent's reply has no JSON object".to_owned()),
    }
}

/// The byte where the reply's last top-level `{` starts: the last `{` met when every `{` and `}`
/// before it is matched. Braces are counted inside strings too, so a string that a malformed
/// value leaves open doesn't hide the result's own braces; the paired braces of a path such as
/// `/items/{id}` don't change the count.
fn outermost(reply: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut found = None;
    for (at, character) in reply.char_indices() {
        match character {
            '{' => {
                if depth == 0 {
                    found = Some(at);
                }
                depth += 1;
            }
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    found
}

/// The line and column, both counted from 1, of the byte at `at` in `text`.
fn place(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at];
    let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
    (before.matches('\n').count() + 1, at - line_start + 1)
}
/// The call's AI credits in the runner's units, rounded up, from Copilot's usage file.
fn spent(usage: &Path, per_unit: u64) -> Option<u64> {
    let usage: Value = serde_json::from_slice(&fs::read(usage).ok()?).ok()?;
    let nano = usage.get("totalNanoAiu")?.as_u64()?;
    Some(nano.div_ceil(NANO.checked_mul(per_unit)?))
}

/// Writes the report the runner reads, as the only line on standard output.
fn report(report: &Value) {
    let mut stdout = io::stdout().lock();
    let _ = writeln!(stdout, "{report}");
    let _ = stdout.flush();
}

/// Refuses the work order before Copilot starts. The report says the work never started, and
/// why, so the runner releases the reservation and counts no attempt.
fn refuse(error: &str) -> ExitCode {
    warn(error);
    report(&json!({ "started": false, "reason": error }));
    ExitCode::from(REFUSED)
}

fn warn(message: &str) {
    let _ = writeln!(io::stderr().lock(), "copilot-dispatch: {message}");
}

/// The model the order's agent runs on when it isn't the one in the arguments for Copilot: the
/// repair model for a repair attempt, or else the agent's own model. When a repair attempt
/// changes the model, says so on standard error, with the failure that caused it.
fn model(options: &Options, order: &Value, step: &str, agent: &str) -> Option<String> {
    let own = options.models.get(&agent.to_lowercase());
    let Some(repair) = &options.repair else {
        return own.cloned();
    };
    let attempt = order["attempt"].as_u64().unwrap_or(1);
    let why = match order["repairs"].as_array().and_then(|tasks| tasks.last()) {
        Some(task) => format!(
            "step `{}`, attempt {}, failed its check: {}",
            task["step"].as_str().unwrap_or("unnamed"),
            task["attempt"],
            brief(task["actual"].as_str().unwrap_or_default())
        ),
        None if attempt > 1 => format!("attempt {attempt} repeats the step"),
        None => return own.cloned(),
    };
    let usual = own
        .map(String::as_str)
        .or_else(|| shared(&options.extra))
        .unwrap_or("Copilot's default");
    if usual != repair {
        warn(&format!(
            "repair escalation for step `{step}`, attempt {attempt}, agent {agent}: model \
             {repair} instead of {usual}, because {why}"
        ));
    }
    Some(repair.clone())
}

/// A failing check's output on one line, cut to its first 400 characters.
fn brief(actual: &str) -> String {
    let line = actual.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(400) {
        Some((at, _)) => format!("{}...", &line[..at]),
        None => line,
    }
}

/// The last `--model` among the arguments for Copilot, in either form.
fn shared(extra: &[String]) -> Option<&str> {
    extra
        .iter()
        .zip(extra.iter().skip(1).map(Some).chain([None]))
        .filter_map(|(arg, next)| match arg.strip_prefix("--model=") {
            Some(model) => Some(model),
            None if arg == "--model" => next.map(String::as_str),
            None => None,
        })
        .last()
}

/// The arguments for Copilot without their `--model` options, in either the `--model <model>`
/// or the `--model=<model>` form, for an agent that has its own model.
fn without_model(extra: &[String]) -> impl Iterator<Item = &String> {
    let mut skip = false;
    extra.iter().filter(move |arg| {
        if std::mem::take(&mut skip) {
            return false;
        }
        skip = *arg == "--model";
        !skip && !arg.starts_with("--model=")
    })
}
