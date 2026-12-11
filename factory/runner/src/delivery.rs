//! Local, single-writer service delivery steps for the factory runner.
mod feedback;
mod gate;
mod publication;
mod record;
mod transport;

use feedback::Source;
use record::{Decision, Layer, Record, head};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env,
    error::Error,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn output(command: &mut Command) -> Result<String> {
    let result = command.output()?;
    if !result.status.success() {
        return Err(format!(
            "{}: {}",
            result.status,
            String::from_utf8_lossy(&result.stderr)
        )
        .into());
    }
    Ok(String::from_utf8(result.stdout)?
        .trim_end_matches(['\r', '\n'])
        .to_owned())
}

fn git(tree: &Path, args: &[&str]) -> Result<String> {
    output(Command::new("git").current_dir(tree).args(args))
}

fn slug(name: &str) -> bool {
    name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn init(dir: &Path, base: &str, args: &[String]) -> Result<()> {
    if !base
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
    {
        return Err("invalid base branch".into());
    }
    let repo = fs::canonicalize(git(Path::new("."), &["rev-parse", "--show-toplevel"])?)?;
    if dir.read_dir()?.next().is_some() {
        return Err("init needs an empty run directory".into());
    }
    for row in git(&repo, &["worktree", "list", "--porcelain", "-z"])?.split('\0') {
        if let Some(tree) = row.strip_prefix("worktree ")
            && dir.starts_with(fs::canonicalize(tree)?)
        {
            return Err("state inside checkout".into());
        }
    }
    git(&repo, &["check-ref-format", &format!("refs/heads/{base}")])?;
    git(
        &repo,
        &["rev-parse", "--verify", &format!("refs/heads/{base}")],
    )?;
    let source = match args {
        [s] if s == "github" => Source::Github,
        [s, p] if s == "fixture" => Source::Fixture(fs::canonicalize(p)?),
        _ => return Err("select github or fixture DIRECTORY".into()),
    };
    Record {
        repo,
        base: base.into(),
        source,
        layers: BTreeMap::new(),
    }
    .save(dir)
}

fn layer(r: &mut Record, dir: &Path, name: &str, parent: &str, scope: &str) -> Result<()> {
    if !slug(name)
        || name == r.base
        || r.layers.contains_key(name)
        || !(parent == r.base || r.layers.contains_key(parent))
    {
        return Err("invalid layer or parent".into());
    }
    let (kind, key) = scope
        .split_once('/')
        .ok_or("expected services/name or shared/name")?;
    if !matches!(kind, "services" | "shared")
        || !slug(key)
        || r.layers.values().any(|l| l.scope == scope)
    {
        return Err("expected one unique slice per layer".into());
    }
    let tree = dir.join(name);
    if tree.try_exists()? {
        return Err("worktree destination exists".into());
    }
    output(
        Command::new("git")
            .current_dir(&r.repo)
            .args(["worktree", "add", "-b", name, "--"])
            .arg(tree)
            .arg(format!("refs/heads/{parent}")),
    )?;
    r.layers.insert(
        name.into(),
        Layer {
            parent: parent.into(),
            scope: scope.into(),
            pr: None,
            published: None,
            handoff: None,
            opening: None,
            check: None,
            feedback: BTreeMap::new(),
        },
    );
    r.save(dir)
}

fn check(record: &mut Record, dir: &Path, name: &str, argv: &[String]) -> Result<()> {
    record.poll(dir, name)?;
    let layer = record.layers.get_mut(name).ok_or("unknown layer")?;
    layer.check = None;
    record.save(dir)?;
    let tree = dir.join(name);
    gate::clean(&tree)?;
    let sha = head(&tree, name)?;
    let (program, parameters) = argv.split_first().ok_or("expected check executable")?;
    if !Command::new(program)
        .args(parameters)
        .current_dir(&tree)
        .stdout(std::process::Stdio::inherit())
        .status()?
        .success()
    {
        return Err("validation command failed".into());
    }
    gate::clean(&tree)?;
    if head(&tree, name)? != sha {
        return Err("head changed during check".into());
    }
    record.layers.get_mut(name).ok_or("unknown layer")?.check = Some((sha, argv.to_vec()));
    record.save(dir)
}

fn decide(record: &mut Record, dir: &Path, args: &[String]) -> Result<()> {
    let [name, id, revision, expected, outcome, reason] = args else {
        return Err("expected layer, identity, revision, head, disposition and reason".into());
    };
    let layer = record.layers.get_mut(name).ok_or("unknown layer")?;
    let entry = layer.feedback.get_mut(id).ok_or("unknown feedback")?;
    let tree = dir.join(name);
    let sha = head(&tree, name)?;
    if entry.revision != revision.parse::<u64>()? || sha != *expected {
        return Err("feedback revision or head changed".into());
    }
    if reason.trim().is_empty() {
        return Err("record a reason".into());
    }
    match outcome.as_str() {
        "applied" => gate::artifacts(
            &tree,
            &entry.observed_head,
            &sha,
            &layer.scope,
            &[&layer.scope],
        )?,
        "no-change" => (),
        _ => return Err("expected applied or no-change".into()),
    }
    entry.decision = Some(Decision {
        head: sha,
        outcome: outcome.clone(),
        reason: reason.clone(),
    });
    record.save(dir)
}

fn attach(record: &mut Record, dir: &Path, name: &str, pr: u64) -> Result<()> {
    let layer = record.layers.get(name).ok_or("unknown layer")?;
    if layer.pr.is_some_and(|old| old != pr) {
        return Err("layer already attached".into());
    }
    if layer.handoff.is_some() {
        return Err("confirm outstanding transport before attaching".into());
    }
    let local = head(&dir.join(name), name)?;
    let lease = layer.published.as_deref().unwrap_or(&local);
    gate::verify_pr(record, name, layer, lease, pr)?;
    let attached = record.layers.get_mut(name).ok_or("unknown layer")?;
    attached.pr = Some(pr);
    attached.published.get_or_insert(local);
    record.poll(dir, name)
}

fn execute(args: &[String]) -> Result<Value> {
    if let [op, id] = args
        && op == "read"
    {
        return Ok(json!(Source::Github.items(id.parse()?)?));
    }
    let [state, op, rest @ ..] = args else {
        return Err("expected STATE STEP or read PR".into());
    };
    let dir = PathBuf::from(state).canonicalize()?;
    run_step(&dir, op, rest)
}

fn run_step(dir: &Path, op: &str, rest: &[String]) -> Result<Value> {
    if let ("init", [base, source @ ..]) = (op, rest) {
        init(dir, base, source)?;
        return Ok(Value::Null);
    }
    let mut r: Record = serde_json::from_slice(&fs::read(dir.join("delivery.json"))?)?;
    match (op, rest) {
        ("layer", [name, parent, scope]) => layer(&mut r, dir, name, parent, scope)?,
        ("attach", [name, id]) => attach(&mut r, dir, name, id.parse()?)?,
        ("check", [name, command @ ..]) => check(&mut r, dir, name, command)?,
        ("open", [name, base, sha]) => return publication::open(&mut r, dir, name, base, sha),
        ("poll" | "prepare", [name]) => {
            r.poll(dir, name)?;
            return if op == "poll" {
                Ok(json!(r.layers[name].feedback))
            } else {
                gate::prepare(&r, dir, name)
            };
        }
        ("decide", args) => decide(&mut r, dir, args)?,
        _ => return transport::run(&mut r, dir, op, rest),
    }
    Ok(Value::Null)
}

fn main() -> Result<()> {
    let result = execute(&env::args().skip(1).collect::<Vec<_>>())?;
    if !result.is_null() {
        writeln!(io::stdout().lock(), "{}", serde_json::to_string(&result)?)?;
    }
    Ok(())
}
