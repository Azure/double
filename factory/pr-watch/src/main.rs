//! Watches Azure Double for pull requests ready for review, reviews each head once with the
//! pr-review workflow, posts the report as a comment, and labels the pull request when the report
//! needs a maintainer: docs/factory/pr-watch.md.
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

use claim::{Decision, DiscussionEntry, Reading, Trust};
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

    /// Reviews `ready` or refreshes the watcher's own review. Before claiming, `wait` lets
    /// watchers that saw the head together look again.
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
        let (mut decision, mut comments) = self.checked(number, &pull, None)?;
        if wait && matches!(decision, Decision::Review { .. }) && self.pause(number, head) {
            (decision, comments) = self.checked(number, &pull, None)?;
        }
        let discussion = || claim::discussion(&comments, &pull.author.login, &self.login);
        let (discussion, prior, target) = match decision {
            Decision::Skip(_) => return Ok(()),
            Decision::Review { earlier } => (
                discussion(),
                review::Prior::Ordinary(earlier),
                ReviewTarget::New,
            ),
            Decision::Update { id, earlier } => {
                let comment = claim::issue_comment(&comments, id)
                    .ok_or_else(|| format!("could not find review comment {id} for {head}"))?;
                let target = ReviewTarget::Refresh(Refresh {
                    id,
                    updated_at: comment.updated_at.clone(),
                    body: comment.body.clone(),
                });
                let entries = discussion();
                let answered = claim::discussion_cutoff(&comments, id, &entries);
                let prior = review::Prior::Refresh { earlier, answered };
                (entries, prior, target)
            }
        };
        let Some(review) = self.prepare(ready, &pull, target, discussion, prior)? else {
            return Ok(());
        };
        self.run_review(ready, &pull, &review)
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

    /// Prepares the run of `pull`. Returns `None`, after logging why, when the review can't proceed.
    fn prepare(
        &self,
        ready: &Ready,
        pull: &github::Pull,
        target: ReviewTarget,
        discussion: Vec<DiscussionEntry>,
        prior: review::Prior,
    ) -> Result<Option<ConfirmedReview<'_>>, String> {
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
            discussion,
            run,
        };
        let prepared = match review::prepare(&setup, request, prior) {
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
        let target = self.confirm(ready, target, &prepared.base);
        if !matches!(&target, Ok(Some(_))) {
            review::discard(&prepared);
        }
        Ok(target?.map(|target| ConfirmedReview {
            setup,
            prepared,
            target,
        }))
    }

    /// Rechecks readiness and the review decision after the run's files are prepared.
    fn confirm(
        &self,
        ready: &Ready,
        target: ReviewTarget,
        base: &str,
    ) -> Result<Option<ReviewTarget>, String> {
        let (number, head) = (ready.number, &ready.head);
        if !still_ready(ready).inspect_err(|_| self.unread.set(true))? {
            log(&format!(
                "#{number}: skipped {head}, pr-dispatch no longer lists it with {} checks",
                ready.checks
            ));
            return Ok(None);
        }
        if matches!(self.options.command, Command::Watch) && !self.welcome(number)? {
            return Ok(None);
        }
        let live = github::pull(number)?;
        if &live.head_ref_oid != head {
            log(&format!(
                "#{number}: skipped {head}, the pull request moved to {}",
                live.head_ref_oid
            ));
            return Ok(None);
        }
        let (current, comments) = self.checked(number, &live, Some(base))?;
        if let ReviewTarget::Refresh(refresh) = &target
            && !refresh.matches(&comments)
        {
            log(&format!(
                "#{number}: skipped {head}, review comment {} changed during preparation",
                refresh.id
            ));
            return Ok(None);
        }
        match (&target, current) {
            (_, Decision::Skip(_)) => Ok(None),
            (ReviewTarget::New, Decision::Review { .. }) => Ok(Some(target)),
            (ReviewTarget::Refresh(refresh), Decision::Update { id, .. }) if refresh.id == id => {
                Ok(Some(target))
            }
            _ => {
                log(&format!(
                    "#{number}: skipped {head}, the review to run changed during preparation"
                ));
                Ok(None)
            }
        }
    }

    /// Runs the review, edits a new claim or the watcher's existing review, and sets the label
    /// when the workflow contract supports it. A dry run prints the review without posting it.
    fn run_review(
        &self,
        ready: &Ready,
        pull: &github::Pull,
        review: &ConfirmedReview<'_>,
    ) -> Result<(), String> {
        let (number, head) = (ready.number, &ready.head);
        let prepared = &review.prepared;
        let post = Post {
            number,
            head,
            login: &self.login,
            agent: &self.options.agent[0],
            dir: prepared.dir(),
        };
        let publication = if self.options.dry_run {
            None
        } else if let ReviewTarget::Refresh(refresh) = &review.target {
            Some(Publication::Refresh(refresh))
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
            Some(Publication::Claim(id))
        };
        self.run_and_publish(&post, publication, pull, &review.setup, prepared)
    }

    /// Runs the prepared review and publishes it, or prints it for a dry run. A failed run or
    /// head mismatch outside a dry run counts as a failure and withdraws only a new claim.
    fn run_and_publish(
        &self,
        post: &Post<'_>,
        publication: Option<Publication<'_>>,
        pull: &github::Pull,
        setup: &review::Setup<'_>,
        prepared: &review::Prepared,
    ) -> Result<(), String> {
        let head = post.head;
        let review = review::run(setup, prepared)
            .and_then(|review| {
                if review.head == head {
                    Ok(review)
                } else {
                    Err(format!("the review read {}, not {head}", review.head))
                }
            })
            .inspect_err(|_| {
                if let Some(publication) = publication {
                    record_failure(&self.options.state, head);
                    post.withdraw_claim(publication);
                }
            })?;
        let at = self.world.now();
        let text = claim::reviewed_with_discussion(
            head,
            &prepared.base,
            at,
            &review.report,
            &self.login,
            post.agent,
            &prepared.answered,
        );
        match publication {
            Some(publication) => {
                self.publish_review(post, publication, pull, prepared, &text, &review.report)
            }
            None => say(&text),
        }
    }

    /// Edits the claim or existing review if it still applies, then sets the label when supported.
    fn publish_review(
        &self,
        post: &Post<'_>,
        publication: Publication<'_>,
        pull: &github::Pull,
        prepared: &review::Prepared,
        text: &str,
        report: &str,
    ) -> Result<(), String> {
        let (number, head) = (post.number, post.head);
        if self.overtaken(post, publication, &prepared.base)? {
            return Ok(());
        }
        let Some(answer) = post.review(publication, text, || {
            if matches!(publication, Publication::Refresh(_)) {
                record_failure(&self.options.state, head);
            }
        })?
        else {
            return Ok(());
        };
        if prepared.contract < maintainer::FROM {
            log(&format!(
                "#{number}: left the `{}` label alone, the trusted branch reviews with contract {}, and a report says whether it needs a maintainer only from contract {}; read the review and set the label by hand",
                api::LABEL,
                prepared.contract,
                maintainer::FROM
            ));
            return Ok(());
        }
        post.label(maintainer::needed(report), || {
            self.label_superseded(post, publication, pull, &answer)
        })
    }

    /// Whether an edit of this comment or another review leaves the label to someone else.
    fn label_superseded(
        &self,
        post: &Post<'_>,
        publication: Publication<'_>,
        pull: &github::Pull,
        answer: &[u8],
    ) -> Result<bool, String> {
        let Post { number, head, .. } = *post;
        let (id, name) = (publication.id(), api::LABEL);
        let posted = github::edited_at(answer)?;
        let mut all = github::comments(number)?;
        if matches!(publication, Publication::Refresh(_))
            && claim::issue_comment(&all, id).is_none_or(|comment| {
                comment
                    .updated_at
                    .as_deref()
                    .is_some_and(|updated| updated > posted.as_str())
            })
        {
            log(&format!(
                "#{number}: left the `{name}` label alone because comment {id} changed"
            ));
            return Ok(true);
        }
        all.extend(github::reviews(number)?);
        // Whoever posted a newer review sets the label for it, whatever its base.
        let superseded = claim::superseded(&all, head, id, &posted, &self.reading(pull, &[]));
        if superseded {
            log(&format!(
                "#{number}: left the `{name}` label alone, someone posted a newer review of {head}"
            ));
        }
        Ok(superseded)
    }

    /// Checks the head before publishing. For a new claim, also checks for other reports and
    /// withdraws the claim if either check fails or the review is no longer needed.
    fn overtaken(
        &self,
        post: &Post<'_>,
        publication: Publication<'_>,
        base: &str,
    ) -> Result<bool, String> {
        let (number, head) = (post.number, post.head);
        let live = github::pull(number)
            .inspect_err(|_| post.withdraw_claim(publication))
            .map_err(|error| {
                format!(
                    "the review of {head} was not posted because the pull request's head couldn't be read: {error}"
                )
            })?;
        if live.head_ref_oid != *head {
            post.withdraw_claim(publication);
            log(&format!(
                "#{number}: skipped {head}, the pull request moved to {}",
                live.head_ref_oid
            ));
            return Ok(true);
        }
        let Publication::Claim(id) = publication else {
            return Ok(false);
        };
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
    ) -> Result<(Decision, Vec<claim::Comment>), String> {
        let head = &pull.head_ref_oid;
        let (comments, bases) = self.reviews(number, pull, base)?;
        let decision = claim::decide_with_discussion(
            &comments,
            head,
            &self.reading(pull, &bases),
            &self.login,
        );
        if let Decision::Skip(why) = &decision {
            log(&format!("#{number}: skipped {head}, {why}"));
        }
        Ok((decision, comments))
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

struct ConfirmedReview<'a> {
    setup: review::Setup<'a>,
    prepared: review::Prepared,
    target: ReviewTarget,
}

enum ReviewTarget {
    New,
    Refresh(Refresh),
}

struct Refresh {
    id: u64,
    updated_at: Option<String>,
    body: String,
}

impl Refresh {
    fn matches(&self, comments: &[claim::Comment]) -> bool {
        claim::issue_comment(comments, self.id).is_some_and(|comment| {
            comment.updated_at == self.updated_at && comment.body == self.body
        })
    }
}

#[derive(Clone, Copy)]
enum Publication<'a> {
    Claim(u64),
    Refresh(&'a Refresh),
}

impl Publication<'_> {
    fn id(self) -> u64 {
        match self {
            Self::Claim(id) => id,
            Self::Refresh(refresh) => refresh.id,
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

    /// Edits the claim or an unchanged review and returns GitHub's answer.
    /// A failed write withdraws only a new claim.
    fn review(
        &self,
        publication: Publication<'_>,
        text: &str,
        failed: impl Fn(),
    ) -> Result<Option<Vec<u8>>, String> {
        let file = write_body(&self.dir.join("review.json"), text).inspect_err(|_| {
            self.withdraw_claim(publication);
            failed();
        })?;
        if let Publication::Refresh(refresh) = publication
            && self.refresh_changed(refresh)?
        {
            return Ok(None);
        }
        match github::edit(publication.id(), &file) {
            Ok(answer) => {
                log(&format!(
                    "#{}: posted the review of {}",
                    self.number, self.head
                ));
                Ok(Some(answer))
            }
            Err(error) => {
                self.withdraw_claim(publication);
                failed();
                Err(format!(
                    "cannot post the review, which is in {}: {error}",
                    file.display()
                ))
            }
        }
    }

    fn refresh_changed(&self, refresh: &Refresh) -> Result<bool, String> {
        let Self { number, head, .. } = *self;
        let comments = github::comments(number).map_err(|error| {
            format!(
                "the review of {head} was not posted because its comment couldn't be read: {error}"
            )
        })?;
        let changed = !refresh.matches(&comments);
        if changed {
            log(&format!(
                "#{number}: skipped {head}, review comment {} changed during the run",
                refresh.id
            ));
        }
        Ok(changed)
    }

    fn withdraw_claim(&self, publication: Publication<'_>) {
        if let Publication::Claim(id) = publication {
            self.withdraw(id);
        }
    }

    /// Adds the label to the pull request when its posted review needs a maintainer, as `needed`
    /// says, and removes it otherwise. A label that is already right isn't written. When a newer
    /// edit or review `superseded` this review, or the pull request moved to another head, the
    /// label is left alone.
    fn label(
        &self,
        needed: bool,
        superseded: impl Fn() -> Result<bool, String>,
    ) -> Result<(), String> {
        let (number, name) = (self.number, api::LABEL);
        let set = || {
            if github::labeled(number)? == needed {
                return Ok(());
            }
            if superseded()? {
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
                "posted the review, which {need} a maintainer, but cannot {verb} the `{name}` label: {error}"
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
