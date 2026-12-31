//! Updates a posted review when a maintainer answers it, without a new commit.
//!
//! The review's marker records when the last maintainer comment it considered was made. A later
//! comment sends the review and that comment back to the review agent, and the watcher edits the
//! review it posted, so a head keeps one review.
use crate::claim::{self, Comment, Earlier, Marker, Reading, State, Trust};
use crate::{FAILURES, Post, Ready, Watcher, api, failures, github, log, record_failure, review};
use serde::Serialize;

/// A maintainer's comment or review, as the review agent reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Answer {
    pub(crate) author: String,
    pub(crate) at: String,
    /// The text, without what it quotes.
    pub(crate) body: String,
    /// Whether the pull request's author wrote it.
    pub(crate) by_author: bool,
}

/// The line that a report on a change to workflows or agent rules holds. Only a maintainer other
/// than the author approves such a change.
const WARNING: &str = "MODIFIES WORKFLOWS OR AGENT RULES";

/// A posted review with comments to consider.
struct Pending {
    /// The review's comment.
    id: u64,
    report: String,
    /// Oldest first, and never empty.
    answers: Vec<Answer>,
    /// The ID of the newest of those comments, which names its failures.
    latest: u64,
}

impl Watcher {
    /// Updates this login's review of `ready`'s head when a maintainer commented since. Only the
    /// account that posted a comment can edit it with the triage role, so each watcher updates
    /// its own reviews.
    pub(crate) fn answer(&self, ready: &Ready, pull: &github::Pull) -> Result<(), String> {
        let (number, head) = (ready.number, &ready.head);
        let author = &pull.author.login;
        let reading = self.reading(author);
        let comments = github::comments(number)?;
        let Some((comment, marker)) = own_review(&comments, head, &reading, &self.login) else {
            return Ok(());
        };
        let mut all = comments.clone();
        all.extend(github::reviews(number)?);
        let Some(pending) = pending(comment, &marker, &all, author) else {
            return Ok(());
        };
        let key = format!("{head}-answer-{}", pending.latest);
        if failures(&self.options.state, &key) >= FAILURES {
            log(&format!(
                "#{number}: left the review of {head}, whose update failed {FAILURES} times here"
            ));
            return Ok(());
        }
        log(&format!(
            "#{number}: a maintainer commented on the review of {head}, updating it"
        ));
        self.update(ready, pull, pending).inspect_err(|_| {
            if !self.options.dry_run {
                record_failure(&self.options.state, &key);
            }
        })
    }

    /// Runs the review agent on the pending comments and edits the review.
    fn update(&self, ready: &Ready, pull: &github::Pull, pending: Pending) -> Result<(), String> {
        let (number, head) = (ready.number, &ready.head);
        let considered = pending.answers.last().map(|answer| answer.at.clone());
        let setup = review::Setup {
            state: &self.options.state,
            source: &self.options.source,
            agent: &self.options.agent,
        };
        let earlier = Earlier {
            head: head.clone(),
            report: pending.report,
            answers: pending.answers,
        };
        let Some(prepared) = self.prepared(&setup, ready, pull, Some(earlier))? else {
            return Ok(());
        };
        let review = review::run(&setup, &prepared)?;
        if &review.head != head {
            return Err(format!("the review read {}, not {head}", review.head));
        }
        let text = claim::reviewed(
            head,
            self.world.now(),
            considered,
            &review.report,
            &self.login,
            &self.options.agent[0],
        );
        if self.options.dry_run {
            return crate::say(&text);
        }
        let live = github::pull(number)?.head_ref_oid;
        if &live != head {
            log(&format!(
                "#{number}: skipped {head}, the pull request moved to {live}"
            ));
            return Ok(());
        }
        let post = Post {
            number,
            head,
            login: &self.login,
            agent: &self.options.agent[0],
            dir: prepared.dir(),
        };
        let file = crate::write_body(&post.dir.join("review.json"), &text)?;
        let answered = github::edit(pending.id, &file)?;
        log(&format!("#{number}: updated the review of {head}"));
        self.set_label(
            &post,
            &pull.author.login,
            prepared.contract,
            &review.report,
            pending.id,
            &answered,
        )
    }
}

/// The newest review of `head` that `login` posted, with its marker.
fn own_review<'a>(
    comments: &'a [Comment],
    head: &str,
    reading: &Reading<'_>,
    login: &str,
) -> Option<(&'a Comment, Marker)> {
    comments
        .iter()
        .filter(|comment| reading.reads(comment) && by(comment, login))
        .filter_map(|comment| Marker::read(&comment.body).map(|marker| (comment, marker)))
        .filter(|(_, marker)| marker.head == head && marker.state == State::Reviewed)
        .max_by_key(|(comment, marker)| (marker.at, comment.id))
}

/// The maintainers' comments in `all` that `review` hasn't considered: those made after the one
/// its marker records, or else after the review's comment was created. The author's don't count
/// for a review of a change to workflows or agent rules.
fn pending(review: &Comment, marker: &Marker, all: &[Comment], author: &str) -> Option<Pending> {
    let since = marker.answered.as_deref().unwrap_or(&review.created_at);
    let report = claim::report(&review.body);
    let rules = report.contains(WARNING);
    let (mut latest, mut answers) = (None, Vec::new());
    for (id, answer) in decisions(all, author) {
        if answer.at.as_str() > since && !(rules && answer.by_author) {
            latest = Some(id);
            answers.push(answer);
        }
    }
    Some(Pending {
        id: review.id,
        report,
        answers,
        latest: latest?,
    })
}

/// What maintainers said in `all`, oldest first, each with its comment's ID. Quoted text and
/// comments that an agent wrote don't count.
pub(crate) fn decisions(all: &[Comment], author: &str) -> Vec<(u64, Answer)> {
    let mut found: Vec<(u64, Answer)> = all
        .iter()
        .filter(|comment| Trust::maintains(&comment.author_association))
        // A draft review has no time, and isn't posted.
        .filter(|comment| !comment.created_at.is_empty())
        .filter_map(|comment| {
            let body = unquoted(&comment.body);
            let user = comment.user.as_ref()?;
            (!body.is_empty() && !agent_wrote(&body)).then(|| {
                let answer = Answer {
                    author: user.login.clone(),
                    at: comment.created_at.clone(),
                    body,
                    by_author: by(comment, author),
                };
                (comment.id, answer)
            })
        })
        .collect();
    found.sort_by(|a, b| a.1.at.cmp(&b.1.at));
    found
}

/// `body` without its Markdown block quotes, including the lines that continue one.
fn unquoted(body: &str) -> String {
    let mut quoting = false;
    let kept: Vec<&str> = body
        .lines()
        .filter(|line| {
            quoting = line.trim_start().starts_with('>') || (quoting && !line.trim().is_empty());
            !quoting
        })
        .collect();
    kept.join("\n").trim().to_owned()
}

fn by(comment: &Comment, login: &str) -> bool {
    comment
        .user
        .as_ref()
        .is_some_and(|user| user.login.eq_ignore_ascii_case(login))
}

/// Whether an agent wrote `body`, though perhaps from a maintainer's account: it is a watcher's
/// comment or a contribution report, or its first or last line says so. A decision that
/// `human-review` posted is a maintainer's, though its last line names an agent.
fn agent_wrote(body: &str) -> bool {
    if body.starts_with(api::DECISION) {
        return false;
    }
    if Marker::read(body).is_some() || claim::is_report(body) {
        return true;
    }
    let mut lines = body
        .lines()
        .map(|line| {
            line.trim_matches(|c: char| c.is_whitespace() || "*_|".contains(c))
                .to_lowercase()
                .replace('’', "'")
        })
        .filter(|line| !line.is_empty());
    let Some(first) = lines.next() else {
        return false;
    };
    let last = lines.next_back().unwrap_or_else(|| first.clone());
    // An agent's signature is a name at a `.local` host, or a name and whose direction it took.
    let signed = last.ends_with("'s direction")
        || last
            .strip_suffix(".local")
            .is_some_and(|rest| rest.contains('@') && !rest.contains(' '));
    signed
        || [first, last].iter().any(|line| {
            let says_ai = line
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word == "ai");
            says_ai
                && (line.ends_with("ai agent")
                    || line.starts_with("i'm ")
                    || line.starts_with("i am ")
                    || ["written by", "posted by", "on behalf of", "(ai agent"]
                        .iter()
                        .any(|phrase| line.contains(phrase)))
        })
}
