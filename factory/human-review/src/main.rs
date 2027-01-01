//! Waits for Azure Double pull requests that need a person's decision, and posts the decision
//! the person makes: docs/factory/human-review.md.
//!
//! An agent runs `wait` in the background, explains each pull request it prints to the person,
//! and runs `post` with their answer. The program never decides and never merges.
#[path = "../../pr-watch/src/api.rs"]
mod api;
#[path = "../../checks/pr-dispatch/src/gh.rs"]
mod gh;
mod github;
mod options;
mod order;
mod questions;
#[path = "../../pr-watch/src/world.rs"]
mod world;

use gh::REPOSITORY;
use github::{Open, Pull, Revision, Submitted, Verdict};
use options::{Answer, Command, Decision, Item, Options, Post};
use questions::MARKER;
use serde::Serialize;
use serde_json::json;
use std::{
    cmp::Reverse,
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use world::World;

/// How long a skipped head or comment stays out of the list, in seconds: a day.
const SKIPPED: u64 = 24 * 60 * 60;

/// The environment variable that sets the time, in seconds since the Unix epoch, for a test.
const CLOCK: &str = "HUMAN_REVIEW_CLOCK";

/// The environment variable that sets the seed of the random waits, for a test.
const SEED: &str = "HUMAN_REVIEW_SEED";

/// A pull request that waits for a person, as `wait` prints it.
#[derive(Serialize)]
struct Waiting {
    number: u64,
    #[serde(flatten)]
    revision: Revision,
    title: String,
    author: String,
    url: String,
    /// Whether it has the label and still waits for a review by this person.
    review: bool,
    questions: Vec<Question>,
    customers: usize,
    blocks: usize,
}

/// A comment that asks the person something.
#[derive(Serialize)]
struct Question {
    comment: String,
    author: String,
}

fn main() -> ExitCode {
    let options = match options::parse(&arguments(), default_state()) {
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
    match run(&options, world) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log(&error);
            ExitCode::FAILURE
        }
    }
}

fn run(options: &Options, world: World) -> Result<(), String> {
    match &options.command {
        Command::Wait { once, interval } => wait(&options.state, *once, *interval, world),
        Command::Post(decision) => post(decision, &options.state),
        Command::Answer(reply) => answer(reply, &options.state),
        Command::Skip { item, for_good } => {
            let at = if *for_good { u64::MAX } else { world.now() };
            match item {
                Item::Comment(comment) => write(&skipped(&options.state, comment), &at.to_string()),
                Item::Revision { number, read } => {
                    let file = skipped(&options.state, &number.to_string());
                    write(&file, &format!("{at}\n{read}"))
                }
            }
        }
    }
}

/// Prints the pull requests that wait for a person, in the order to decide them, as soon as one does. With
/// `once` it looks once, prints an empty list when none waits, and fails when it can't look.
fn wait(state: &Path, once: bool, interval: u64, mut world: World) -> Result<(), String> {
    loop {
        match look(state, world.now()) {
            Ok(waiting) if once || !waiting.is_empty() => return say(&json!(waiting).to_string()),
            Ok(_) => {}
            Err(error) if once => return Err(error),
            Err(error) => log(&error),
        }
        let jitter = world.random(interval / 4);
        world.sleep(interval.saturating_add(jitter));
    }
}

/// The pull requests that wait for the person signed in to GitHub CLI, for a review or an answer:
/// customer requests first, then what blocks the most, then the oldest. One that can't be compared
/// with its base doesn't hide the others, but when nothing else waits, the look failed. Dependabot's
/// pull requests never wait.
fn look(state: &Path, now: u64) -> Result<Vec<Waiting>, String> {
    let (pulls, login) = github::open()?;
    let (mut waiting, mut failures) = (Vec::new(), Vec::new());
    for pull in pulls.iter().filter(|pull| !pull.by_dependabot()) {
        let labeled = pull.labeled() && !pull.is_draft && !pull.by(&login);
        let questions = open_questions(pull, &login, state, now)?;
        if !labeled && questions.is_empty() {
            continue;
        }
        let number = pull.number;
        let revision = match github::revision(&pull.head_ref_oid, &pull.base_ref_name) {
            Ok(revision) => revision,
            Err(error) => {
                failures.push(format!(
                    "#{number} can't be compared with its base: {error}"
                ));
                continue;
            }
        };
        let review = labeled
            && !pull
                .reviews
                .nodes
                .iter()
                .any(|review| asks_for_changes(review, &revision))
            && !is_skipped(state, &number.to_string(), Some(&revision), now)?;
        if !review && questions.is_empty() {
            continue;
        }
        waiting.push(Waiting {
            number,
            revision,
            title: pull.title.clone(),
            author: pull.author(),
            url: pull.url.clone(),
            review,
            questions,
            customers: order::customers(pull),
            blocks: order::blocks(pull, &pulls),
        });
    }
    if !failures.is_empty() {
        let failures = failures.join("\n");
        if waiting.is_empty() {
            return Err(failures);
        }
        log(&failures);
    }
    waiting.sort_by_key(|pull| (Reverse(pull.customers), Reverse(pull.blocks), pull.number));
    Ok(waiting)
}

/// The comments on `pull` by others that ask `login`, or any maintainer, and that nobody they ask
/// has answered and `login` hasn't skipped.
fn open_questions(
    pull: &Open,
    login: &str,
    state: &Path,
    now: u64,
) -> Result<Vec<Question>, String> {
    let conversation = pull.conversation();
    let mut open = Vec::new();
    for comment in &conversation {
        let Some((_, id)) = comment.url.rsplit_once('#') else {
            continue;
        };
        if comment.by(login) {
            continue;
        }
        if let Some(asked) = questions::asks(&comment.body, login)
            && !questions::answered(&conversation, login, asked, &comment.url)
            && !is_skipped(state, id, None, now)?
        {
            open.push(Question {
                comment: id.to_owned(),
                author: comment.author(),
            });
        }
    }
    Ok(open)
}

/// Whether `review` is a maintainer's decision to ask for changes to `revision`. The label stays
/// on such a pull request, which waits for its author until its diff changes. An approval doesn't
/// hide a pull request: one given on GitHub leaves the label on, and a person has to settle that.
fn asks_for_changes(review: &Verdict, revision: &Revision) -> bool {
    let body = &review.comment.body;
    review.state == "CHANGES_REQUESTED"
        && body.starts_with(MARKER)
        && body.contains(&read_lines(revision))
        && order::maintains(&review.comment.author_association)
}

/// The file that says when the person skipped `item`, the number of a pull request or a comment.
/// The highest time means that they skipped it for good. For a pull request, the second line is
/// the revision they skipped.
fn skipped(state: &Path, item: &str) -> PathBuf {
    state.join("skipped").join(item)
}

/// Whether the person skipped `item`, at `revision` if it has one, for good or less than a day
/// before `now`.
fn is_skipped(
    state: &Path,
    item: &str,
    revision: Option<&Revision>,
    now: u64,
) -> Result<bool, String> {
    let file = skipped(state, item);
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(format!("cannot read `{}`: {error}", file.display())),
    };
    let mut lines = text.lines();
    let at: u64 = lines
        .next()
        .unwrap_or_default()
        .parse()
        .map_err(|error| format!("`{}` doesn't hold a time: {error}", file.display()))?;
    Ok(lines.next() == revision.map(Revision::to_string).as_deref()
        && now < at.saturating_add(SKIPPED))
}

/// Submits the person's decision as a review of what they read, dismisses the reviews it answers,
/// and removes the label after an approval. It posts nothing when the pull request isn't the one
/// they decided on, or a review to dismiss isn't blocking it.
fn post(post: &Post, state: &Path) -> Result<(), String> {
    let number = post.number;
    let text = body(&post.body)?;
    let login = gh::login()?;
    let pull = still_open(number)?;
    if pull
        .user
        .as_ref()
        .is_some_and(|author| author.login.eq_ignore_ascii_case(&login))
    {
        return Err(format!(
            "#{number} is @{login}'s own, so another maintainer decides; nothing was posted"
        ));
    }
    unchanged(number, &pull, &post.read)?;
    if !post.dismiss.is_empty() {
        let reviews = github::reviews(number)?;
        for id in &post.dismiss {
            if !reviews
                .iter()
                .any(|review| review.id == *id && review.state == "CHANGES_REQUESTED")
            {
                return Err(format!(
                    "review {id} doesn't ask for changes to #{number}; nothing was posted"
                ));
            }
        }
    }

    let head = &post.read.head;
    let body = format!(
        "{MARKER}\n{text}\n\n{}{}{}",
        read_lines(&post.read),
        answered_lines(number, &post.answers),
        signature(&login)
    );
    let event = match post.decision {
        Decision::Approve => "APPROVE",
        Decision::RequestChanges => "REQUEST_CHANGES",
    };
    let review = json!({ "commit_id": head, "event": event, "body": body });
    let request = record(state, head, &review.to_string())?;
    let answer = github::submit(number, &request).map_err(|error| {
        format!(
            "the decision on #{number} may be posted, so read the pull request's reviews before you post again: {error}"
        )
    })?;
    follow(post, &answer)
        .map_err(|error| format!("the decision on #{number} is posted, but {error}"))
}

/// Posts the person's answer to questions as a comment, which also works on their own pull
/// request. It decides nothing about the merge, so the label and the reviews stay as they are.
fn answer(reply: &Answer, state: &Path) -> Result<(), String> {
    let number = reply.number;
    let text = body(&reply.body)?;
    let login = gh::login()?;
    unchanged(number, &still_open(number)?, &reply.read)?;
    let body = format!(
        "{MARKER}\n{text}\n\n{}{}{}",
        read_lines(&reply.read),
        answered_lines(number, &reply.answers),
        signature(&login)
    );
    let comment = json!({ "body": body }).to_string();
    let request = record(state, &format!("answer-{number}"), &comment)?;
    let answer = github::comment(number, &request).map_err(|error| {
        format!(
            "the answer on #{number} may be posted, so read the pull request's comments before you post again: {error}"
        )
    })?;
    let posted: Submitted = serde_json::from_slice(&answer).map_err(|error| {
        format!("the answer on #{number} is posted, but GitHub's answer can't be read: {error}")
    })?;
    say(&posted.html_url)
}

/// The text of a decision or an answer in `file`.
fn body(file: &Path) -> Result<String, String> {
    let text = fs::read_to_string(file)
        .map_err(|error| format!("cannot read `{}`: {error}", file.display()))?;
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("`{}` is empty", file.display()));
    }
    Ok(text.to_owned())
}

/// The pull request `number`, which must be open.
fn still_open(number: u64) -> Result<Pull, String> {
    let pull = github::pull(number)?;
    if pull.state == "open" {
        Ok(pull)
    } else {
        Err(format!("#{number} is {}; nothing was posted", pull.state))
    }
}

/// Checks that `pull`, whose number is `number`, still holds what the person `read`.
fn unchanged(number: u64, pull: &Pull, read: &Revision) -> Result<(), String> {
    let now = pull.revision()?;
    if now == *read {
        Ok(())
    } else {
        Err(format!(
            "#{number} was {read} and is now {now}; nothing was posted"
        ))
    }
}

/// The lines that say what the person read, which `wait` compares with a later diff.
fn read_lines(read: &Revision) -> String {
    let Revision {
        head,
        base,
        merge_base,
    } = read;
    format!("Head: {head}\nBase: `{base}`\nMerge base: {merge_base}\n")
}

/// A line for each of `comments` on the pull request `number`, which `wait` reads as answered.
fn answered_lines(number: u64, comments: &[String]) -> String {
    comments
        .iter()
        .map(|comment| {
            let url = format!("https://github.com/{REPOSITORY}/pull/{number}#{comment}");
            questions::answer(&url) + "\n"
        })
        .collect()
}

/// The note at the end of everything the program posts.
fn signature(login: &str) -> String {
    format!("\nPosted by an AI agent on behalf of @{login}, who made this decision.")
}

/// Makes the changes that follow a posted decision, whose `answer` GitHub gave, and prints the
/// decision's address.
fn follow(post: &Post, answer: &[u8]) -> Result<(), String> {
    let number = post.number;
    let submitted: Submitted = serde_json::from_slice(answer).map_err(|error| {
        format!("GitHub's answer can't be read, so no review was dismissed and the label is unchanged: {error}")
    })?;
    let url = submitted.html_url;
    say(&url)?;
    let read = github::pull(number).and_then(|pull| Ok((pull.revision()?, pull)));
    let (now, pull) = read.map_err(|error| {
        format!("the pull request can't be read again, so no review was dismissed and the label is unchanged: {error}")
    })?;
    if now != post.read {
        return Err(format!(
            "the pull request is now {now}, so no review was dismissed and the label is unchanged"
        ));
    }
    let mut failures = Vec::new();
    for id in &post.dismiss {
        let message = format!("A maintainer decided the question this review raised: {url}");
        if let Err(error) = github::dismiss(number, *id, &message) {
            failures.push(format!("review {id} wasn't dismissed: {error}"));
        }
    }
    if post.decision == Decision::Approve
        && pull.labeled()
        && let Err(error) = api::unlabel(number)
    {
        failures.push(format!("the `{}` label is still on: {error}", api::LABEL));
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

/// Writes `text` to a new file whose name starts with `name`, and returns its path. Each post
/// sends a file of its own, so two at once can't send each other's text.
fn record(state: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    let folder = state.join("decisions");
    fs::create_dir_all(&folder)
        .map_err(|error| format!("cannot create `{}`: {error}", folder.display()))?;
    let mut count: u64 = 1;
    loop {
        let file = folder.join(format!("{name}-{count}.json"));
        let written = File::create_new(&file).and_then(|mut new| new.write_all(text.as_bytes()));
        match written {
            Ok(()) => return Ok(file),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => count += 1,
            Err(error) => return Err(format!("cannot write `{}`: {error}", file.display())),
        }
    }
}

/// Writes `text` to `file`, and creates its folder first.
fn write(file: &Path, text: &str) -> Result<(), String> {
    file.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(file, text))
        .map_err(|error| format!("cannot write `{}`: {error}", file.display()))
}

/// Writes `line` to standard output.
fn say(line: &str) -> Result<(), String> {
    writeln!(io::stdout().lock(), "{line}").map_err(|error| format!("cannot write: {error}"))
}

/// Writes `line` to standard error. A line that can't be written is dropped.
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

/// The state folder without `--state`: `azure-double/human-review` in the person's cache folder.
/// That is `$XDG_CACHE_HOME`, or else the system's own. A path that isn't absolute is ignored, as
/// the XDG Base Directory Specification says. Windows has no separate folder for caches, and
/// Azure Double keeps its installation root in `%LOCALAPPDATA%\azure-double`, so the name differs
/// there.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn default_state() -> Option<PathBuf> {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let cache = absolute("XDG_CACHE_HOME")
        .map(|cache| cache.join("azure-double"))
        .or_else(|| {
            if cfg!(windows) {
                absolute("LOCALAPPDATA").map(|local| local.join("azure-double-cache"))
            } else if cfg!(target_os = "macos") {
                absolute("HOME").map(|home| home.join("Library/Caches/azure-double"))
            } else {
                absolute("HOME").map(|home| home.join(".cache/azure-double"))
            }
        })?;
    Some(cache.join("human-review"))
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
