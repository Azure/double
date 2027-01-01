//! Watches Azure Double for pull requests ready for review, reviews each head once with the
//! pr-review workflow, posts the report as a comment, and labels the pull request when a person
//! must review it: docs/factory/pr-watch.md.
//!
//! Several people can run a watcher at once. Before a review, a watcher posts a comment that
//! claims the head, and it edits that comment into the review when the review is done. Another
//! watcher skips a head with a recent claim, or with a review from anyone, and waits a random time
//! before it claims, so two watchers seldom claim the same head.
mod api;
mod claim;
mod evidence;
#[path = "../../checks/pr-dispatch/src/gh.rs"]
mod gh;
mod github;
#[path = "../../checks/prompts/src/maintainer.rs"]
mod maintainer;
mod options;
mod process;
mod review;
mod world;

use claim::{Decision, Earlier, Reading, Trust};
use options::{Command, Options};
use serde::Deserialize;
use std::{
    cell::Cell,
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use world::World;

/// A claim this old or older is taken over. It is longer than a run can take: the workflow's
/// two attempts of 30 minutes each, their checks, and the preparation.
const STALE: u64 = 3 * 60 * 60;

/// A head whose run failed this many times on this machine isn't tried again.
const FAILURES: u32 = 2;

/// The environment variable that sets the time, in seconds since the Unix epoch, for a test.
const CLOCK: &str = "PR_WATCH_CLOCK";

/// The environment variable that sets the seed of the random waits, for a test.
const SEED: &str = "PR_WATCH_SEED";

/// A pull request that `pr-dispatch` lists as ready for review.
#[derive(Debug, PartialEq, Eq, Deserialize)]
struct Ready {
    number: u64,
    head: String,
    checks: String,
}

/// The command line, the surroundings, and the signed-in login, which every stage reads.
struct Watcher {
    options: Options,
    world: World,
    login: String,
    trust: Trust,
    /// Whether a read of `pr-dispatch` before a claim failed in this look.
    unread: Cell<bool>,
}

/// The labels of a pull request that changes workflows or agent rules, which always needs
/// [`api::LABEL`] too. Only a maintainer removes them.
const MODIFIES: [&str; 2] = ["modifies workflows", "modifies agent rules"];

fn main() -> ExitCode {
    // The watcher runs programs in other folders, so a relative state path must not reach them.
    let options = match options::parse(&arguments()).and_then(|mut options| {
        options.state = std::path::absolute(&options.state)
            .map_err(|error| format!("cannot resolve `{}`: {error}", options.state.display()))?;
        Ok(options)
    }) {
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
    match run(options, world) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log(&error);
            ExitCode::FAILURE
        }
    }
}

fn run(options: Options, world: World) -> Result<(), String> {
    let login = gh::login()?;
    let mut logins = options.trust.clone();
    logins.push(login.clone());
    let mut watcher = Watcher {
        options,
        world,
        login,
        trust: Trust { logins },
        unread: Cell::new(false),
    };
    match watcher.options.command {
        Command::Review(number) => watcher.review_number(number),
        Command::Watch => watcher.watch(),
    }
}

impl Watcher {
    /// Reviews pull request `number` now, when `pr-dispatch` lists it as ready.
    fn review_number(&mut self, number: u64) -> Result<(), String> {
        let ready = queue()?
            .into_iter()
            .find(|ready| ready.number == number)
            .ok_or_else(|| {
                format!(
                    "pull request #{number} isn't ready for review: pr-dispatch doesn't list it"
                )
            })?;
        self.consider(&ready, false)
    }

    /// Reviews each ready pull request whose checks passed and whose author is trusted, then
    /// waits and looks again. With
    /// `--once` it looks once, and fails when it can't read the queue, or can't read it again
    /// before a claim.
    fn watch(&mut self) -> Result<(), String> {
        loop {
            self.unread.set(false);
            match queue() {
                Ok(queue) => {
                    for ready in queue.iter().filter(|ready| ready.checks == "passed") {
                        let welcome = self.welcome(ready.number);
                        let result = welcome.and_then(|welcome| {
                            if welcome {
                                self.consider(ready, true)
                            } else {
                                Ok(())
                            }
                        });
                        if let Err(error) = result {
                            log(&format!("#{}: {error}", ready.number));
                        }
                    }
                }
                Err(error) if self.options.once => return Err(error),
                Err(error) => log(&error),
            }
            if self.options.once {
                return if self.unread.get() {
                    Err("pr-dispatch couldn't be read again before a claim".to_owned())
                } else {
                    Ok(())
                };
            }
            let interval = self.options.interval;
            let jitter = self.world.random(interval / 4);
            self.world.sleep(interval.saturating_add(jitter));
        }
    }

    /// Whether the author of pull request `number` is trusted, as an owner, member, or
    /// collaborator, or a login given with `--trust`: `watch` never starts a review of a
    /// stranger's pull request by itself.
    fn welcome(&self, number: u64) -> Result<bool, String> {
        let opener = github::opener(number)?;
        let trusted = self
            .trust
            .trusts_author(opener.user.as_ref(), &opener.author_association);
        if !trusted {
            let login = opener.user.map_or_else(String::new, |user| user.login);
            log(&format!(
                "#{number}: skipped, its author {login} ({}) isn't trusted",
                opener.author_association
            ));
        }
        Ok(trusted)
    }

    /// Reviews `ready` unless someone reviewed its head or another watcher claimed it. With `wait`,
    /// it waits a random time first and looks again, so watchers that saw the head together seldom
    /// both claim it.
    fn consider(&mut self, ready: &Ready, wait: bool) -> Result<(), String> {
        let number = ready.number;
        let head = &ready.head;
        if failures(&self.options.state, head) >= FAILURES {
            log(&format!(
                "#{number}: skipped {head}, whose review failed {FAILURES} times here"
            ));
            return Ok(());
        }
        let pull = github::pull(number)?;
        if &pull.head_ref_oid != head {
            log(&format!(
                "#{number}: skipped {head}, the pull request moved to {}",
                pull.head_ref_oid
            ));
            return Ok(());
        }
        let mut decision = self.checked(number, &pull, None)?;
        if wait && matches!(decision, Decision::Review { .. }) && self.pause(number, head) {
            decision = self.checked(number, &pull, None)?;
        }
        let Decision::Review { earlier } = decision else {
            return Ok(());
        };
        let Some((setup, prepared)) = self.prepare(ready, &pull, earlier)? else {
            return Ok(());
        };
        self.claim_and_run(ready, &pull, &setup, &prepared)
    }

    /// Waits a random time before claiming `head`, and returns whether it waited.
    fn pause(&mut self, number: u64, head: &str) -> bool {
        let most = self.options.wait;
        if most == 0 {
            return false;
        }
        let pause = most / 6 + self.world.random(most - most / 6);
        log(&format!(
            "#{number}: waiting {pause} seconds before claiming {head}"
        ));
        self.world.sleep(pause);
        true
    }

    /// Prepares the run of `pull`. Returns `None`, after logging why, when the head can't be
    /// reviewed or another watcher claimed it meanwhile.
    fn prepare(
        &self,
        ready: &Ready,
        pull: &github::Pull,
        earlier: Option<Earlier>,
    ) -> Result<Option<(review::Setup<'_>, review::Prepared)>, String> {
        let (number, head) = (ready.number, &ready.head);
        let setup = review::Setup {
            state: &self.options.state,
            source: &self.options.source,
            agent: &self.options.agent,
        };
        let name = format!(
            "pr-{number}-{}-{}",
            &head[..head.len().min(12)],
            self.world.now()
        );
        let run = reserve(&self.options.state.join("runs"), &name)?;
        let reserved = self.options.state.join("runs").join(&run);
        let request = review::Request {
            number,
            head,
            checks: &ready.checks,
            pull,
            earlier,
            run,
        };
        let prepared = match review::prepare(&setup, request) {
            Ok(review::Preparation::Ready(prepared)) => *prepared,
            Err(error) => {
                let _ = fs::remove_dir_all(&reserved);
                return Err(error);
            }
            Ok(review::Preparation::Skip(why)) => {
                let _ = fs::remove_dir_all(&reserved);
                log(&format!("#{number}: skipped {head}, {why}"));
                return Ok(None);
            }
        };
        // Preparing takes a while, so look once more before claiming: the pull request may no
        // longer be ready, `watch` may no longer trust its author, its head may have moved, or
        // someone may have reviewed or claimed it.
        let go = still_ready(ready)
            .inspect_err(|_| self.unread.set(true))
            .and_then(|listed| {
                if !listed {
                    log(&format!(
                        "#{number}: skipped {head}, pr-dispatch no longer lists it with {} checks",
                        ready.checks
                    ));
                    return Ok(false);
                }
                if matches!(self.options.command, Command::Watch) && !self.welcome(number)? {
                    return Ok(false);
                }
                let live = github::pull(number)?;
                if &live.head_ref_oid == head {
                    Ok(!matches!(
                        self.checked(number, &live, Some(&prepared.base))?,
                        Decision::Skip(_)
                    ))
                } else {
                    log(&format!(
                        "#{number}: skipped {head}, the pull request moved to {}",
                        live.head_ref_oid
                    ));
                    Ok(false)
                }
            });
        if go != Ok(true) {
            review::discard(&prepared);
        }
        Ok(go?.then_some((setup, prepared)))
    }

    /// Claims the head, runs the review, edits the claim into it, and sets the label, unless the
    /// trusted branch's contract is older than the maintainer line. Withdraws the claim if, after
    /// the run, the head moved, someone else posted a report of it, or either can't be read. In a dry
    /// run it claims nothing, prints the review, and leaves the label alone.
    fn claim_and_run(
        &self,
        ready: &Ready,
        pull: &github::Pull,
        setup: &review::Setup<'_>,
        prepared: &review::Prepared,
    ) -> Result<(), String> {
        let (number, head) = (ready.number, &ready.head);
        let post = Post {
            number,
            head,
            login: &self.login,
            agent: &self.options.agent[0],
            dir: prepared.dir(),
        };
        let claimed = if self.options.dry_run {
            None
        } else {
            // A claim that can't be posted, for example on a locked conversation, counts as a
            // failure, so the watcher doesn't prepare the head again on every look.
            let id = post.claim(self.world.now()).inspect_err(|_| {
                record_failure(&self.options.state, head);
                review::discard(prepared);
            })?;
            let outranked =
                self.reviews(number, pull, Some(&prepared.base))
                    .map(|(comments, bases)| {
                        claim::outranked(&comments, head, id, &self.reading(pull, &bases))
                    });
            if outranked != Ok(false) {
                post.withdraw(id);
                review::discard(prepared);
                return outranked.map(|_| {
                    log(&format!(
                        "#{number}: skipped {head}, someone else claimed or reviewed it first"
                    ));
                });
            }
            Some(id)
        };
        let result = review::run(setup, prepared).and_then(|review| {
            if &review.head == head {
                Ok(review)
            } else {
                Err(format!("the review read {}, not {head}", review.head))
            }
        });
        let review = match result {
            Ok(review) => review,
            Err(error) => {
                if let Some(id) = claimed {
                    record_failure(&self.options.state, head);
                    post.withdraw(id);
                }
                return Err(error);
            }
        };
        let text = claim::reviewed(
            head,
            &prepared.base,
            self.world.now(),
            &review.report,
            &self.login,
            post.agent,
        );
        match claimed {
            Some(id) => {
                if self.overtaken(&post, id, &prepared.base)? {
                    return Ok(());
                }
                let answer = post.review(id, &text)?;
                if prepared.contract < maintainer::FROM {
                    log(&format!(
                        "#{number}: left the `{}` label alone, the trusted branch reviews with contract {}, and a report says whether it needs a maintainer only from contract {}; read the review and set the label by hand",
                        api::LABEL,
                        prepared.contract,
                        maintainer::FROM
                    ));
                    return Ok(());
                }
                post.label(needs_human(&review.report), |needed| {
                    let posted = github::edited_at(&answer)?;
                    let all = activity(number)?;
                    // An approval or a newer review settles the label, whatever its base.
                    let reading = self.reading(pull, &[]);
                    Ok(claim::settled(&all, head, id, &posted, needed, &reading))
                })
            }
            None => say(&text),
        }
    }

    /// Whether the head moved, or someone else posted a report of it, during the run. Withdraws the
    /// claim `id` then, and also when either can't be read.
    fn overtaken(&self, post: &Post<'_>, id: u64, base: &str) -> Result<bool, String> {
        let (number, head) = (post.number, post.head);
        let live = github::pull(number)
            .inspect_err(|_| post.withdraw(id))
            .map_err(|error| {
                format!(
                    "the review of {head} was not posted because the pull request's head couldn't be read: {error}"
                )
            })?;
        if live.head_ref_oid != *head {
            post.withdraw(id);
            log(&format!(
                "#{number}: skipped {head}, the pull request moved to {}",
                live.head_ref_oid
            ));
            return Ok(true);
        }
        let reviewed = self
            .reviews(number, &live, Some(base))
            .map(|(all, bases)| claim::reviewed_already(&all, head, &self.reading(&live, &bases)))
            .inspect_err(|_| post.withdraw(id))
            .map_err(|error| {
                format!(
                    "the review of {head} was not posted because the pull request's other reviews couldn't be read: {error}"
                )
            })?;
        if reviewed {
            post.withdraw(id);
            log(&format!(
                "#{number}: skipped {head}, someone else posted a report of it during the run"
            ));
        }
        Ok(reviewed)
    }

    /// Whether to review `pull`'s head now, after logging a skip. `base` is as in
    /// [`Watcher::reviews`].
    fn checked(
        &self,
        number: u64,
        pull: &github::Pull,
        base: Option<&str>,
    ) -> Result<Decision, String> {
        let head = &pull.head_ref_oid;
        let (comments, bases) = self.reviews(number, pull, base)?;
        let decision = claim::decide(&comments, head, &self.reading(pull, &bases));
        if let Decision::Skip(why) = &decision {
            log(&format!("#{number}: skipped {head}, {why}"));
        }
        Ok(decision)
    }

    /// The pull request's comments and submitted reviews, and the bases that the reviews of its head
    /// name and that still fit: where the head left such a base is where it left the target branch.
    /// So a report can name that commit or a later tip of the branch. `base` is where the head left
    /// the target branch, or `None` to ask GitHub, which it does only when a review names a base.
    fn reviews(
        &self,
        number: u64,
        pull: &github::Pull,
        base: Option<&str>,
    ) -> Result<(Vec<claim::Comment>, Vec<String>), String> {
        let head = &pull.head_ref_oid;
        let comments = activity(number)?;
        let named = claim::bases(&comments, head, &self.reading(pull, &[]));
        if named.is_empty() {
            return Ok((comments, named));
        }
        let current = match base {
            Some(base) => Some(base.to_owned()),
            None => github::merge_base(&pull.base_ref_name, head)?,
        };
        let mut fit = Vec::new();
        for base in named {
            if current.as_ref() == Some(&base)
                || (current.is_some() && github::merge_base(&base, head)? == current)
            {
                fit.push(base);
            }
        }
        Ok((comments, fit))
    }

    fn reading<'a>(&'a self, pull: &'a github::Pull, bases: &'a [String]) -> Reading<'a> {
        Reading {
            now: self.world.now(),
            stale: STALE,
            trust: &self.trust,
            author: &pull.author.login,
            bases,
            // A person who names a pull request asks for its report, which merging needs, so only
            // `watch` leaves a head to whoever decided on it.
            decisions: matches!(self.options.command, Command::Watch),
        }
    }
}

/// The comments a watcher posts for one head.
struct Post<'a> {
    number: u64,
    head: &'a str,
    login: &'a str,
    agent: &'a str,
    /// The run's folder, which keeps each comment as the watcher sent it.
    dir: PathBuf,
}

impl Post<'_> {
    /// Posts the claim, dated `at`, and returns the comment's ID.
    fn claim(&self, at: u64) -> Result<u64, String> {
        let text = claim::claim(self.head, at, self.login, self.agent);
        let id = github::post(
            self.number,
            &write_body(&self.dir.join("claim.json"), &text)?,
        )?;
        log(&format!("#{}: claimed {}", self.number, self.head));
        Ok(id)
    }

    /// Edits the claim `id` into the review `text` and returns GitHub's answer. When the review
    /// can't be saved or the edit fails, it deletes the claim, so the head doesn't look taken, and
    /// says where a saved review is.
    fn review(&self, id: u64, text: &str) -> Result<Vec<u8>, String> {
        let file = write_body(&self.dir.join("review.json"), text).inspect_err(|_| {
            self.withdraw(id);
        })?;
        match github::edit(id, &file) {
            Ok(answer) => {
                log(&format!(
                    "#{}: posted the review of {}",
                    self.number, self.head
                ));
                Ok(answer)
            }
            Err(error) => {
                self.withdraw(id);
                Err(format!(
                    "cannot post the review, which is in {}: {error}",
                    file.display()
                ))
            }
        }
    }

    /// Adds the label to the pull request when its posted review needs a maintainer, as `needed`
    /// says, or when it has one of the [`MODIFIES`] labels, and removes it otherwise. A label that
    /// is already right isn't written. When `settled` gives a reason to leave the label, which can
    /// depend on whether the label is needed, or when the pull request moved to another head, the
    /// label is left alone.
    fn label(
        &self,
        needed: bool,
        settled: impl Fn(bool) -> Result<Option<String>, String>,
    ) -> Result<(), String> {
        let (number, name) = (self.number, api::LABEL);
        let labels = github::labels(number).map_err(|error| {
            if needed {
                format!(
                    "posted the review, which needs a maintainer, but cannot add the `{name}` label: {error}"
                )
            } else {
                format!(
                    "posted the review, but cannot read the pull request's labels, so check whether it needs the `{name}` label: {error}"
                )
            }
        })?;
        let has = |name: &str| labels.iter().any(|label| label == name);
        let needed = needed || MODIFIES.into_iter().any(has);
        let set = || {
            if has(name) == needed {
                return Ok(());
            }
            if let Some(reason) = settled(needed)? {
                log(&format!(
                    "#{number}: left the `{name}` label alone, {reason}"
                ));
                return Ok(());
            }
            // GitHub can't change a label only for a given head, so check the head last.
            let live = github::pull(number)?.head_ref_oid;
            if live != self.head {
                log(&format!(
                    "#{number}: left the `{name}` label alone, the pull request moved to {live}"
                ));
                return Ok(());
            }
            let done = if needed {
                github::label(number)?;
                "added"
            } else {
                api::unlabel(number)?;
                "removed"
            };
            log(&format!("#{number}: {done} the `{name}` label"));
            Ok(())
        };
        set().map_err(|error: String| {
            let (verb, need) = if needed {
                ("add", "needs")
            } else {
                ("remove", "doesn't need")
            };
            format!(
                "posted the review of a pull request that {need} a maintainer, but cannot {verb} the `{name}` label: {error}"
            )
        })
    }

    /// Deletes the claim `id`, logging a failure, since the claim only delays other watchers.
    fn withdraw(&self, id: u64) {
        if let Err(error) = github::delete(id) {
            log(&format!(
                "#{}: cannot remove the claim: {error}",
                self.number
            ));
        }
    }
}

/// Whether `report` says that a person must review the pull request: it has the maintainer line, or
/// the warning that the change modifies workflows or agent rules. Like that line, the warning comes
/// before the first table.
fn needs_human(report: &str) -> bool {
    maintainer::needed(report)
        || report
            .lines()
            .take_while(|line| !line.starts_with('|'))
            .any(|line| line.starts_with("> **THIS PULL REQUEST MODIFIES "))
}

/// The comments on the pull request `number` and the reviews submitted on it.
fn activity(number: u64) -> Result<Vec<claim::Comment>, String> {
    let mut all = github::comments(number)?;
    all.extend(github::reviews(number)?);
    Ok(all)
}

/// The pull requests `pr-dispatch` lists as ready for review.
fn queue() -> Result<Vec<Ready>, String> {
    let out = process::run("pr-dispatch", &[], None, &[])?;
    serde_json::from_slice(&out)
        .map_err(|error| format!("pr-dispatch returned unexpected JSON: {error}"))
}

/// Whether `pr-dispatch` still lists `ready` at the same head with the same checks.
fn still_ready(ready: &Ready) -> Result<bool, String> {
    Ok(queue()?.contains(ready))
}

/// Writes a comment's text as the JSON body GitHub's API takes, and returns the file.
fn write_body(file: &Path, body: &str) -> Result<PathBuf, String> {
    let json = serde_json::json!({ "body": body });
    fs::write(file, json.to_string())
        .map_err(|error| format!("cannot write {}: {error}", file.display()))?;
    Ok(file.to_path_buf())
}

/// Creates the run folder `name` in `runs`, or `name-2` up to `name-100` when another review,
/// in this or another watcher sharing the state folder, holds it already. Creating the folder
/// reserves the name, so two watchers never write into the same run.
fn reserve(runs: &Path, name: &str) -> Result<String, String> {
    fs::create_dir_all(runs)
        .map_err(|error| format!("cannot create {}: {error}", runs.display()))?;
    for n in 1..=100 {
        let run = if n == 1 {
            name.to_owned()
        } else {
            format!("{name}-{n}")
        };
        match fs::create_dir(runs.join(&run)) {
            Ok(()) => return Ok(run),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(format!(
                    "cannot create {}: {error}",
                    runs.join(&run).display()
                ));
            }
        }
    }
    Err(format!(
        "100 runs named {name} already exist in {}",
        runs.display()
    ))
}

/// How many times the run that reviews `head` failed on this machine.
fn failures(state: &Path, head: &str) -> u32 {
    fs::read_to_string(state.join("failed").join(head))
        .ok()
        .and_then(|count| count.trim().parse().ok())
        .unwrap_or(0)
}

fn record_failure(state: &Path, head: &str) {
    let dir = state.join("failed");
    let count = failures(state, head) + 1;
    // A count that can't be written only means the head is tried again.
    let _ = fs::create_dir_all(&dir).and_then(|()| fs::write(dir.join(head), count.to_string()));
}

/// Writes `line` to standard output.
fn say(line: &str) -> Result<(), String> {
    writeln!(io::stdout().lock(), "{line}").map_err(|error| format!("cannot write: {error}"))
}

/// Writes `line` to standard error. A line that can't be written is dropped, so the watcher
/// keeps working.
pub(crate) fn log(line: &str) {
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

#[cfg(test)]
mod tests {
    use super::reserve;
    use std::{fs, sync::Barrier, thread};

    /// Two callers that reserve the same name at the same moment, as two watchers sharing a
    /// state folder do, both succeed and get folders of their own.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test owns a scratch folder under the system's temporary directory"
    )]
    fn simultaneous_reservations_get_distinct_folders() {
        // `reserve` creates the scratch root atomically too, so the test removes only its own.
        let temp = std::env::temp_dir();
        let root =
            temp.join(reserve(&temp, &format!("pr-watch-reserve-{}", std::process::id())).unwrap());
        for round in 0..20 {
            let runs = root.join(round.to_string());
            let barrier = Barrier::new(2);
            let names: Vec<Result<String, String>> = thread::scope(|scope| {
                let callers: Vec<_> = (0..2)
                    .map(|_| {
                        scope.spawn(|| {
                            barrier.wait();
                            reserve(&runs, "pr-7-head-1")
                        })
                    })
                    .collect();
                callers
                    .into_iter()
                    .map(|caller| caller.join().unwrap())
                    .collect()
            });
            let [Ok(first), Ok(second)] = names.as_slice() else {
                panic!("{names:?}");
            };
            assert_ne!(first, second);
            assert!(runs.join(first).is_dir() && runs.join(second).is_dir());
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
