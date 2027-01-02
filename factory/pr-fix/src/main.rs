//! Watches the open pull requests of the signed-in author in Azure Double and says what each one
//! needs to keep passing CI and answer its reviews. It reruns the jobs that failed on
//! infrastructure, and starts one bounded agent run at a time for the rest:
//! docs/factory/pr-fix.md.
//!
//! The loop never calls a model, so what it holds doesn't grow while it runs. Each look reads the
//! pull requests from GitHub again and the agent runs from the state folder, and the fixer
//! remembers only the last line it logged about each open pull request.
mod agent;
mod attempts;
#[expect(
    dead_code,
    reason = "the fixer reads reports and trusts authors as the watcher does, not its claims"
)]
#[path = "../../pr-watch/src/claim.rs"]
mod claim;
mod classify;
#[expect(
    dead_code,
    reason = "the fixer parses GitHub's times and times agent runs, not the runner's record"
)]
#[path = "../../runner/src/run/clock.rs"]
mod clock;
#[path = "../../checks/pr-dispatch/src/gh.rs"]
mod gh;
mod github;
mod options;
#[path = "../../runner/src/run/dispatch/tree.rs"]
mod tree;
#[path = "../../pr-watch/src/world.rs"]
mod world;

use attempts::Attempt;
use claim::Trust;
use classify::{Pull, Rerun, Work};
use github::Check;
use options::Options;
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    io::{self, Write},
    process::ExitCode,
};
use world::World;

/// The environment variable that sets the time, in seconds since the Unix epoch, for a test.
const CLOCK: &str = "PR_FIX_CLOCK";

/// The environment variable that sets the seed of the random waits, for a test.
const SEED: &str = "PR_FIX_SEED";

/// The command line, the surroundings, the signed-in login, and the last line logged about each
/// open pull request, so a look that finds nothing new logs nothing.
struct Fixer {
    options: Options,
    world: World,
    login: String,
    trust: Trust,
    said: BTreeMap<u64, String>,
}

fn main() -> ExitCode {
    let options = match options::parse(&arguments()) {
        Ok(options) => options,
        Err(error) => {
            log(&format!("{error}\n{}", options::USAGE));
            return ExitCode::from(2);
        }
    };
    let world = match (setting(CLOCK), setting(SEED)) {
        (Ok(clock), Ok(seed)) => World::new(clock, seed),
        (Err(error), _) | (_, Err(error)) => {
            log(&error);
            return ExitCode::from(2);
        }
    };
    let result = gh::login().and_then(|login| {
        Fixer {
            options,
            world,
            trust: Trust {
                logins: vec![login.clone()],
            },
            login,
            said: BTreeMap::new(),
        }
        .watch()
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log(&error);
            ExitCode::FAILURE
        }
    }
}

impl Fixer {
    /// Looks at the pull requests every interval, plus a random tenth of it. With `--once`, looks
    /// once and fails when the pull requests can't be read.
    fn watch(&mut self) -> Result<(), String> {
        loop {
            if let Err(error) = self.look() {
                if self.options.once {
                    return Err(error);
                }
                log(&error);
            }
            if self.options.once {
                return Ok(());
            }
            let wait = self.options.interval + self.world.random(self.options.interval / 10);
            self.world.sleep(wait);
        }
    }

    fn look(&mut self) -> Result<(), String> {
        let open = github::open(&self.login)?;
        let numbers: Vec<u64> = open.iter().map(|pull| pull.number).collect();
        self.said.retain(|number, _| numbers.contains(number));
        attempts::prune(&self.options.state, &numbers)?;
        for pull in &open {
            if pull.is_draft || self.options.skip.contains(&pull.number) {
                continue;
            }
            match self.tend(pull) {
                Ok(line) | Err(line) => self.say(pull.number, &line),
            }
        }
        Ok(())
    }

    /// Reruns the pull request's jobs that failed on infrastructure, and starts an agent run for
    /// what else it needs once it's quiet, unless an agent run already tried that at its head or
    /// the pull request had `--runs` agent runs since a person's latest activity.
    fn tend(&self, pull: &Pull) -> Result<String, String> {
        let state = &self.options.state;
        let recorded = attempts::read(state, pull.number)?;
        let human = attempts::human(pull, &self.login, &self.trust, &recorded);
        let runs = attempts::since(recorded.clone(), human);
        if runs != recorded {
            attempts::write(state, pull.number, &runs)?;
        }
        let mut notes = Vec::new();
        let failed = if classify::conflict(pull) {
            Vec::new()
        } else {
            let failed = github::failed(pull.number)?;
            if !failed.is_empty() && attempts::tried(&runs, &pull.head, Work::FailedCi) {
                return Ok(format!("{}: {}", Work::FailedCi.name(), tried(&pull.head)));
            }
            self.reruns(failed, &mut notes)?
        };
        let work = classify::classify(pull, &self.login, &self.trust, !failed.is_empty());
        if work == Work::Ok {
            if notes.is_empty() {
                notes.push("ok".to_owned());
            }
            return Ok(notes.join("; "));
        }
        let name = match work {
            Work::FailedCi => {
                let names: Vec<&str> = failed.iter().map(|check| check.name.as_str()).collect();
                format!("{} ({})", work.name(), names.join(", "))
            }
            _ => work.name().to_owned(),
        };
        if let Err(line) = self.need(pull, work, &runs) {
            notes.push(format!("{name}: {line}"));
            return Ok(notes.join("; "));
        }
        notes.push(format!("{name}: starts an agent for {}", pull.head));
        log(&format!("#{}: {}", pull.number, notes.join("; ")));
        self.start(pull, work, runs)
    }

    /// Whether the fixer starts an agent run for `work` on the pull request now, or else why not.
    fn need(&self, pull: &Pull, work: Work, runs: &[Attempt]) -> Result<(), String> {
        if attempts::tried(runs, &pull.head, work) {
            return Err(tried(&pull.head));
        }
        if runs.len() >= self.options.runs {
            return Err(format!(
                "needs a person after {} agent run(s) since a person's latest activity",
                runs.len()
            ));
        }
        let quiet = classify::last_activity(pull, &self.trust) + classify::QUIET;
        let now = self.world.now();
        if now < quiet {
            let minutes = (quiet - now).div_ceil(60);
            let unit = if minutes == 1 { "minute" } else { "minutes" };
            return Err(format!("waits for {minutes} quiet {unit}"));
        }
        if self.options.dry_run {
            return Err(format!("would start an agent for {}", pull.head));
        }
        Ok(())
    }

    /// Records an agent run for `work` at the pull request's head, runs it, and records when it
    /// ended.
    fn start(&self, pull: &Pull, work: Work, mut runs: Vec<Attempt>) -> Result<String, String> {
        let state = &self.options.state;
        let start = self.world.now();
        runs.push(Attempt {
            head: pull.head.clone(),
            work: work.name().to_owned(),
            start,
            end: start + self.options.timeout.saturating_mul(60),
        });
        attempts::write(state, pull.number, &runs)?;
        let ended = agent::fix(&self.options, pull.number, work, &pull.head);
        if let Some(run) = runs.last_mut() {
            run.end = self.world.now();
        }
        attempts::write(state, pull.number, &runs)?;
        Ok(format!("the agent run ended with {}", ended?))
    }

    /// Reruns the failed and cancelled jobs of each workflow run behind `failed` whose failed jobs
    /// all failed on infrastructure, once the run ends, and returns the checks that failed for
    /// another reason. A run whose checks were only cancelled is rerun without reading its log. A
    /// check that no workflow run reports failed for another reason. It adds what it did to `notes`.
    fn reruns(&self, failed: Vec<Check>, notes: &mut Vec<String>) -> Result<Vec<Check>, String> {
        let mut real = Vec::new();
        let mut runs: BTreeMap<u64, Vec<Check>> = BTreeMap::new();
        for check in failed {
            match classify::run_id(&check.link) {
                Some(id) => runs.entry(id).or_default().push(check),
                None => real.push(check),
            }
        }
        for (id, checks) in runs {
            let run = github::run(id)?;
            let decision = classify::rerun(&run.status, run.attempt);
            if decision == Rerun::Wait {
                notes.push(format!("failed-ci: waits for run {id} to end"));
                continue;
            }
            let cancelled = checks.iter().all(|check| check.bucket == "cancel");
            if !cancelled && !classify::infrastructure(&github::failed_log(id)?) {
                real.extend(checks);
                continue;
            }
            let names: Vec<&str> = checks.iter().map(|check| check.name.as_str()).collect();
            let names = names.join(", ");
            notes.push(match decision {
                Rerun::Exhausted => format!(
                    "failed-ci: run {id} failed on infrastructure after {} reruns, so a person looks",
                    classify::RERUNS
                ),
                _ if self.options.dry_run => format!("failed-ci: would rerun run {id} ({names})"),
                _ => {
                    github::rerun(id)?;
                    format!("failed-ci: reruns run {id}, which failed on infrastructure ({names})")
                }
            });
        }
        Ok(real)
    }

    /// Logs `line` about pull request `number` unless it's the last line logged about it.
    fn say(&mut self, number: u64, line: &str) {
        if self.said.get(&number).map(String::as_str) != Some(line) {
            log(&format!("#{number}: {line}"));
            self.said.insert(number, line.to_owned());
        }
    }
}

/// What the fixer says when an agent run already tried the work at `head`.
fn tried(head: &str) -> String {
    format!("an agent run tried {head} already, so a person looks")
}

/// Writes `line` to standard error. A line that can't be written is dropped, so the fixer keeps
/// working.
fn log(line: &str) {
    let _ = writeln!(io::stderr().lock(), "{line}");
}

/// The arguments after the program's name.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn arguments() -> Vec<String> {
    env::args_os()
        .skip(1)
        .map(|arg: OsString| arg.to_string_lossy().into_owned())
        .collect()
}

/// The whole number in the environment variable `name`, if it's set.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn setting(name: &str) -> Result<Option<u64>, String> {
    let Some(value) = env::var_os(name) else {
        return Ok(None);
    };
    let value = value.to_string_lossy();
    value
        .parse()
        .map(Some)
        .map_err(|error| format!("`{name}` is `{value}`, which isn't a whole number: {error}"))
}
