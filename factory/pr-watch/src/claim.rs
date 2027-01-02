//! The comment that claims a pull request's head for review and then holds the review.
//!
//! Each comment the watcher posts starts with a marker line, an HTML comment that GitHub doesn't
//! render: `<!-- pr-watch {"head":"SHA","state":"reviewing","at":SECONDS} -->`. `state` is
//! `reviewing` while a watcher reviews the head and `reviewed` once the comment holds the
//! review. `at` is when the comment took that state, in seconds since the Unix epoch.
//!
//! Anyone who can comment can write a marker, so a watcher reads only the markers of trusted
//! authors: the repository's owners, members, and collaborators, as GitHub reports each
//! comment's `author_association`, and the logins the watcher is told to trust. It never reads
//! the markers of the pull request's author, who could otherwise hold off a review of their own
//! pull request.
//!
//! People and other tools review pull requests too, without a marker. A watcher reads the
//! contribution reports and the review decisions of the same authors. New maintainer discussion
//! can refresh the signed-in watcher's own report.
use azure_double_markdown::{Block, top_level};
use serde::{Deserialize, Serialize};

/// The start of a marker line.
const OPEN: &str = "<!-- pr-watch ";

/// The end of a marker line.
const CLOSE: &str = " -->";

/// How far ahead of the watcher's clock a claim may be dated, in seconds, for clocks that differ.
/// A claim dated later can't hold a head.
const SKEW: u64 = 5 * 60;

/// The start of a contribution report's heading, before its result.
const HEADING: &str = "### Contribution review: ";

/// The start of the paragraph in a report's header that says which head the report read.
const REVISION: &str = "Reviewed head `";

/// What comes between the head and the base in that paragraph.
const BASE: &str = " against base `";

/// The start of the note that ends each comment.
const NOTE_START: &str = "\n\n---\n";

/// The watcher's documentation.
const DOCS: &str = "https://github.com/Azure/double/blob/main/docs/factory/pr-watch.md";

/// Where the watcher is in a head's review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    /// A watcher claimed the head and is reviewing it.
    Reviewing,
    /// The comment holds a legacy review without a discussion cutoff.
    Reviewed,
    /// The recorded discussion cutoffs, with legacy omissions preserved.
    Answered {
        comments: Option<String>,
        reviews: Option<String>,
    },
}

impl State {
    fn is_reviewed(&self) -> bool {
        !matches!(self, Self::Reviewing)
    }

    fn cutoffs<'a>(&'a self, posted: &'a str) -> (&'a str, &'a str) {
        match self {
            Self::Answered { comments, reviews } => {
                let comments = comments.as_deref().unwrap_or(posted);
                (comments, reviews.as_deref().unwrap_or(comments))
            }
            _ => (posted, posted),
        }
    }
}

/// What a marker line records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "MarkerFields", into = "MarkerFields")]
pub(crate) struct Marker {
    pub(crate) head: String,
    pub(crate) state: State,
    pub(crate) at: u64,
    /// The base that the head's review compared it with. A claim has none, and neither has the
    /// marker of an older watcher.
    pub(crate) base: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum MarkerState {
    Reviewing,
    Reviewed,
}

/// Both kinds of completed review use `reviewed` on GitHub.
#[derive(Serialize, Deserialize)]
struct MarkerFields {
    head: String,
    state: MarkerState,
    at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answered: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answered_reviews: Option<String>,
}

impl From<MarkerFields> for Marker {
    fn from(fields: MarkerFields) -> Self {
        Self {
            head: fields.head,
            state: match fields.state {
                MarkerState::Reviewing => State::Reviewing,
                MarkerState::Reviewed => match (fields.answered, fields.answered_reviews) {
                    (None, None) => State::Reviewed,
                    (comments, reviews) => State::Answered { comments, reviews },
                },
            },
            at: fields.at,
            base: fields.base,
        }
    }
}

impl From<Marker> for MarkerFields {
    fn from(marker: Marker) -> Self {
        let (state, answered, answered_reviews) = match marker.state {
            State::Reviewing => (MarkerState::Reviewing, None, None),
            State::Reviewed => (MarkerState::Reviewed, None, None),
            State::Answered { comments, reviews } => (MarkerState::Reviewed, comments, reviews),
        };
        Self {
            head: marker.head,
            state,
            at: marker.at,
            base: marker.base,
            answered,
            answered_reviews,
        }
    }
}

/// What a review read: the head, and the base it names, if it names one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Read {
    head: String,
    base: Option<String>,
}

impl Marker {
    /// The marker line.
    fn line(&self) -> String {
        let json = serde_json::to_string(self).unwrap_or_default();
        format!("{OPEN}{json}{CLOSE}")
    }

    /// The marker on the first line of `body`, if the body starts with one that names a full
    /// commit SHA.
    pub(crate) fn read(body: &str) -> Option<Self> {
        let line = body.lines().next()?.trim_end();
        let json = line.strip_prefix(OPEN)?.strip_suffix(CLOSE)?;
        let marker: Self = serde_json::from_str(json).ok()?;
        full_sha(&marker.head).then_some(marker)
    }
}

/// Whether `text` is a full commit SHA.
fn full_sha(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// A comment on the pull request, or a review submitted on it, as GitHub returns it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Comment {
    pub(crate) id: u64,
    pub(crate) body: String,
    #[serde(default)]
    pub(crate) user: Option<User>,
    #[serde(default)]
    pub(crate) author_association: String,
    /// When the comment was created or the review was submitted. GitHub writes every time in the
    /// same UTC format, so times compare as text.
    #[serde(default, alias = "submitted_at")]
    pub(crate) created_at: String,
    /// When the comment last changed. A submitted review has none.
    #[serde(default)]
    pub(crate) updated_at: Option<String>,
    /// The head a review was submitted on, which can be newer than the head it read, so it says
    /// what a decision is on and never what a report read. A comment has none.
    #[serde(default)]
    pub(crate) commit_id: Option<String>,
    /// What a submitted review decided, such as `APPROVED`, or `PENDING` for a draft that only its
    /// author sees. A comment has none.
    #[serde(default)]
    pub(crate) state: Option<String>,
}

impl Comment {
    /// The states of a review that decided on the pull request. A dismissed review doesn't count,
    /// because it was withdrawn, and neither does one that only comments.
    const DECIDED: [&'static str; 2] = ["APPROVED", "CHANGES_REQUESTED"];

    /// When the comment's review was posted. A watcher edits its claim into the review, and only
    /// the marker of such a comment says `reviewed`, so that review dates from the edit. Any other
    /// review dates from when it was created, because a later edit, such as a fixed typo, doesn't
    /// make it a newer review.
    fn posted(&self) -> &str {
        let edited = self
            .updated_at
            .as_deref()
            .filter(|_| Marker::read(&self.body).is_some_and(|marker| marker.state.is_reviewed()));
        edited.unwrap_or(&self.created_at)
    }

    fn is_submitted_review(&self) -> bool {
        self.state.is_some() || self.commit_id.is_some()
    }

    /// The head and base that the comment's contribution report is of, if it holds a report. The report's
    /// `Reviewed head` paragraph must name the full head and the full base it read. A dismissed
    /// review was withdrawn, so its report doesn't count.
    fn reported(&self) -> Option<(&str, &str)> {
        if self.state.as_deref() == Some("DISMISSED") {
            return None;
        }
        report_revisions(&self.body)
    }

    /// The head and the base that the comment's `reviewed` marker or its contribution report is of.
    /// A marker without a base takes the one that its own report names.
    fn reviewed(&self) -> Option<Read> {
        let reported = self.reported();
        if let Some(marker) = Marker::read(&self.body) {
            let named = || {
                reported
                    .filter(|(head, _)| *head == marker.head)
                    .map(|(_, base)| base.to_owned())
            };
            return marker.state.is_reviewed().then(|| Read {
                base: marker.base.clone().or_else(named),
                head: marker.head.clone(),
            });
        }
        reported.map(|(head, base)| Read {
            head: head.to_owned(),
            base: Some(base.to_owned()),
        })
    }

    /// The head that a submitted review without a report approved or requested changes on.
    fn decided(&self) -> Option<&str> {
        let decided = self
            .state
            .as_deref()
            .is_some_and(|state| Self::DECIDED.contains(&state));
        self.commit_id
            .as_deref()
            .filter(|_| decided && self.reported().is_none())
    }

    /// The review in the comment, for a re-review to check: its report and the head it read.
    fn earlier(&self) -> Option<Earlier> {
        let head = self.reviewed().filter(|read| full_sha(&read.head))?.head;
        let report = if Marker::read(&self.body).is_some() {
            report(&self.body)
        } else {
            self.body.trim().to_owned()
        };
        Some(Earlier { head, report })
    }
}

/// The head and base in a contribution report's revision paragraph.
pub(crate) fn report_revisions(body: &str) -> Option<(&str, &str)> {
    let read = header(body)?
        .into_iter()
        .find_map(|paragraph| paragraph.strip_prefix(REVISION))?;
    let (head, rest) = read.split_once('`')?;
    let (base, _) = rest.strip_prefix(BASE)?.split_once('`')?;
    (full_sha(head) && full_sha(base)).then_some((head, base))
}

/// The paragraphs under the heading of the contribution report in `body`, up to the next `#`
/// heading. Only headings and paragraphs that no other block holds count, so one that a code block,
/// a block quote, a list, or an HTML comment holds is passed over. The report's heading must be the
/// first `#` heading, and other text can come before it. Text underlined with `-` or `=` is passed
/// over too, because a line of `-` meant as a rule makes the text above it a heading.
fn header(body: &str) -> Option<Vec<&str>> {
    let mut blocks = top_level(body)
        .into_iter()
        .filter(|block| !matches!(block, Block::Heading(text) if !text.starts_with('#')))
        .skip_while(|block| matches!(block, Block::Paragraph(_)));
    let Some(Block::Heading(first)) = blocks.next() else {
        return None;
    };
    first.starts_with(HEADING).then(|| {
        blocks
            .map_while(|block| match block {
                Block::Paragraph(text) => Some(text),
                Block::Heading(_) => None,
            })
            .collect()
    })
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct User {
    pub(crate) login: String,
}

/// The authors whose markers a watcher reads, and whose pull requests `watch` reviews.
#[derive(Debug)]
pub(crate) struct Trust {
    /// Logins trusted whatever their association, such as the watcher's own.
    pub(crate) logins: Vec<String>,
}

impl Trust {
    /// Associations GitHub gives the people who can push to the repository or administer it.
    const ASSOCIATIONS: [&'static str; 3] = ["OWNER", "MEMBER", "COLLABORATOR"];

    fn trusts(&self, comment: &Comment) -> bool {
        self.trusts_author(comment.user.as_ref(), &comment.author_association)
    }

    /// Whether `user`, whom GitHub gives `association` with the repository, is trusted.
    pub(crate) fn trusts_author(&self, user: Option<&User>, association: &str) -> bool {
        Self::ASSOCIATIONS.contains(&association)
            || user.is_some_and(|user| {
                self.logins
                    .iter()
                    .any(|login| login.eq_ignore_ascii_case(&user.login))
            })
    }
}

/// An earlier review of another head, or of this one against another base, which a re-review checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Earlier {
    pub(crate) head: String,
    /// The review's report, without a watcher's marker line and closing note.
    pub(crate) report: String,
}

/// Whether to review a pull request's head now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Someone reviewed the head, or another watcher is reviewing it.
    Skip(&'static str),
    /// Review the head, as a re-review of `earlier` when it's given.
    Review { earlier: Option<Earlier> },
    /// Refresh the watcher's own review comment with new maintainer discussion.
    Update { id: u64, earlier: Earlier },
}

/// What a watcher reads from the comments and submitted reviews: when it reads them, how old a
/// claim may be before another watcher takes the head over, whose it reads, the pull request's
/// author, whose it doesn't, whether a decision without a report holds off a review, and the bases
/// that a review of the head can name and still hold one off.
pub(crate) struct Reading<'a> {
    pub(crate) now: u64,
    pub(crate) stale: u64,
    pub(crate) trust: &'a Trust,
    pub(crate) author: &'a str,
    pub(crate) decisions: bool,
    pub(crate) bases: &'a [String],
}

impl Reading<'_> {
    /// Whether the watcher reads `comment`: a trusted author posted it, who isn't the pull
    /// request's author. A draft review isn't posted yet.
    fn reads(&self, comment: &Comment) -> bool {
        comment.state.as_deref() != Some("PENDING")
            && self.trust.trusts(comment)
            && !comment
                .user
                .as_ref()
                .is_some_and(|user| user.login.eq_ignore_ascii_case(self.author))
    }

    fn reviewed(&self, comment: &Comment, head: &str) -> bool {
        self.reads(comment)
            && comment.reviewed().is_some_and(|read| {
                read.head == head && read.base.is_none_or(|base| self.bases.contains(&base))
            })
    }
}

/// Decides from the pull request's `comments`, which include its submitted reviews, whether to
/// review `head`. A claim of the head that is `stale` seconds old or older is taken over: its
/// watcher stopped, or its run took longer than any run should. A claim dated more than `SKEW`
/// ahead of `now` doesn't count. The earlier review is the newest report of another head, or of this
/// one against a base that no longer fits. A watcher
/// posts a review only while its head is current, so the order in which the comments were created is
/// the order of their heads, and a later edit of one doesn't change it.
pub(crate) fn decide(comments: &[Comment], head: &str, reading: &Reading<'_>) -> Decision {
    let Reading { now, stale, .. } = *reading;
    if reviewed_already(comments, head, reading) {
        return Decision::Skip("reviewed");
    }
    let read = || comments.iter().filter(|comment| reading.reads(comment));
    if reading.decisions && read().any(|comment| comment.decided() == Some(head)) {
        return Decision::Skip("decided");
    }
    let claimed = read()
        .filter_map(|comment| Marker::read(&comment.body))
        .any(|marker| {
            marker.head == head
                && marker.state == State::Reviewing
                && marker.at <= now.saturating_add(SKEW)
                && now.saturating_sub(marker.at) < stale
        });
    if claimed {
        return Decision::Skip("claimed");
    }
    let earlier = read()
        .filter_map(|comment| comment.earlier().map(|earlier| (comment, earlier)))
        .max_by_key(|(comment, _)| {
            let at = Marker::read(&comment.body).map(|marker| marker.at);
            (&comment.created_at, at, comment.id)
        })
        .map(|(_, earlier)| earlier);
    Decision::Review { earlier }
}

/// Decides as [`decide`] does, except that a head the signed-in `watcher_login` reviewed is looked
/// at again when a maintainer's entry is newer than the cutoff for its discussion stream.
/// Only the watcher's own review comment is updated in place.
pub(crate) fn decide_with_discussion(
    comments: &[Comment],
    head: &str,
    reading: &Reading<'_>,
    watcher_login: &str,
) -> Decision {
    let decision = decide(comments, head, reading);
    if decision != Decision::Skip("reviewed") {
        return decision;
    }
    let own = comments
        .iter()
        .filter(|comment| {
            !comment.is_submitted_review()
                && comment
                    .user
                    .as_ref()
                    .is_some_and(|user| user.login.eq_ignore_ascii_case(watcher_login))
                && reading.reviewed(comment, head)
        })
        .filter_map(|comment| {
            let marker = Marker::read(&comment.body)?;
            Some((comment, marker))
        })
        .max_by_key(|&(comment, _)| (comment.posted(), comment.id));
    if let Some((comment, marker)) = own
        && has_new_discussion(comments, reading.author, watcher_login, &marker, comment)
        && let Some(earlier) = comment.earlier()
    {
        return Decision::Update {
            id: comment.id,
            earlier,
        };
    }
    decision
}

fn has_new_discussion(
    comments: &[Comment],
    pr_author: &str,
    watcher_login: &str,
    marker: &Marker,
    own: &Comment,
) -> bool {
    let (issue_cutoff, review_cutoff) = marker.state.cutoffs(own.posted());
    maintainer_entries(comments, pr_author, watcher_login).any(|(_, comment)| {
        let cutoff = if comment.is_submitted_review() {
            review_cutoff
        } else {
            issue_cutoff
        };
        comment.created_at.as_str() > cutoff
    })
}

/// The issue comment with this ID. Submitted reviews can have an ID in common with a comment.
pub(crate) fn issue_comment(comments: &[Comment], id: u64) -> Option<&Comment> {
    comments
        .iter()
        .find(|comment| comment.id == id && !comment.is_submitted_review())
}

/// The earliest cutoff among the streams in the refresh input, if the marker records `answered`.
pub(crate) fn discussion_cutoff(
    comments: &[Comment],
    id: u64,
    discussion: &[DiscussionEntry],
) -> Option<String> {
    let comment = issue_comment(comments, id)?;
    let marker = Marker::read(&comment.body)?;
    let State::Answered {
        comments: Some(_), ..
    } = &marker.state
    else {
        return None;
    };
    let (issue_cutoff, review_cutoff) = marker.state.cutoffs(comment.posted());
    Some(
        discussion
            .iter()
            .map(|entry| {
                if entry.submitted_review {
                    review_cutoff
                } else {
                    issue_cutoff
                }
            })
            .min()
            .unwrap_or(issue_cutoff)
            .to_owned(),
    )
}

/// A maintainer's comment or submitted review body, as the review's `discussion` input gives it.
#[derive(Serialize)]
pub(crate) struct DiscussionEntry {
    author: String,
    /// When the comment was created or the review was submitted, in GitHub's UTC format.
    at: String,
    body: String,
    #[serde(skip)]
    submitted_review: bool,
}

/// The newest delivered timestamp in each stream, or an empty string for an empty stream.
#[derive(Default)]
pub(crate) struct DiscussionCutoffs {
    comments: String,
    reviews: String,
}

impl DiscussionCutoffs {
    pub(crate) fn delivered(discussion: &[DiscussionEntry]) -> Self {
        let (mut comments, mut reviews) = ("", "");
        for entry in discussion {
            let cutoff = if entry.submitted_review {
                &mut reviews
            } else {
                &mut comments
            };
            *cutoff = (*cutoff).max(entry.at.as_str());
        }
        Self {
            comments: comments.to_owned(),
            reviews: reviews.to_owned(),
        }
    }
}

/// The maintainers' comments and submitted review bodies in `comments`, oldest first. The pull
/// request's author, the signed-in watcher, markers, contribution reports, drafts, and empty
/// reviews don't count.
pub(crate) fn discussion(
    comments: &[Comment],
    pr_author: &str,
    watcher_login: &str,
) -> Vec<DiscussionEntry> {
    let mut entries: Vec<_> = maintainer_entries(comments, pr_author, watcher_login)
        .map(|(user, comment)| DiscussionEntry {
            author: user.login.clone(),
            at: comment.created_at.clone(),
            body: comment.body.clone(),
            submitted_review: comment.is_submitted_review(),
        })
        .collect();
    entries.sort_by(|left, right| left.at.cmp(&right.at));
    entries
}

fn maintainer_entries<'a>(
    comments: &'a [Comment],
    pr_author: &str,
    watcher_login: &str,
) -> impl Iterator<Item = (&'a User, &'a Comment)> {
    comments.iter().filter_map(move |comment| {
        let user = comment.user.as_ref()?;
        (Trust::ASSOCIATIONS.contains(&comment.author_association.as_str())
            && !user.login.eq_ignore_ascii_case(pr_author)
            && !user.login.eq_ignore_ascii_case(watcher_login)
            && !comment.created_at.is_empty()
            && comment.state.as_deref() != Some("PENDING")
            && (!comment.is_submitted_review() || !comment.body.trim().is_empty())
            && Marker::read(&comment.body).is_none()
            && header(&comment.body).is_none())
        .then_some((user, comment))
    })
}

/// The bases that the reviews of `head` in `comments` name, each once. A marker can hold anything as
/// its base, and only a full SHA is one.
pub(crate) fn bases(comments: &[Comment], head: &str, reading: &Reading<'_>) -> Vec<String> {
    let mut bases: Vec<String> = comments
        .iter()
        .filter(|comment| reading.reads(comment))
        .filter_map(|comment| comment.reviewed().filter(|read| read.head == head)?.base)
        .filter(|base| full_sha(base))
        .collect();
    bases.sort_unstable();
    bases.dedup();
    bases
}

/// Whether `comments` hold a contribution report of `head`, whoever posted it and with whatever
/// tool, against one of the bases that fit. A review that names no base counts.
pub(crate) fn reviewed_already(comments: &[Comment], head: &str, reading: &Reading<'_>) -> bool {
    comments
        .iter()
        .any(|comment| reading.reviewed(comment, head))
}

/// Whether, after a watcher posted its claim `mine`, anyone's review or an earlier claim of `head`
/// holds it off, so the watcher withdraws its claim. A later claim doesn't count: its watcher
/// withdraws instead. GitHub numbers submitted reviews apart from comments, so their IDs don't say
/// which came first.
pub(crate) fn outranked(
    comments: &[Comment],
    head: &str,
    mine: u64,
    reading: &Reading<'_>,
) -> bool {
    let earlier: Vec<Comment> = comments
        .iter()
        .filter(|comment| {
            let claim =
                Marker::read(&comment.body).is_some_and(|marker| marker.state == State::Reviewing);
            !claim || comment.id < mine
        })
        .cloned()
        .collect();
    matches!(decide(&earlier, head, reading), Decision::Skip(_))
}

/// Whether `comments` hold a contribution review of `head` that is newer than the watcher's own,
/// comment `mine`, which it posted at `posted`. A review from the same second counts as newer,
/// because nothing says which came first.
pub(crate) fn superseded(
    comments: &[Comment],
    head: &str,
    mine: u64,
    posted: &str,
    reading: &Reading<'_>,
) -> bool {
    comments.iter().any(|comment| {
        comment.id != mine
            && comment.posted() >= posted
            && reading.reads(comment)
            && comment.reported().is_some_and(|(read, _)| read == head)
    })
}

/// The report in a review comment's `body`: the text between the marker line and the note.
fn report(body: &str) -> String {
    let text = body.split_once('\n').map_or("", |(_, rest)| rest);
    let text = text
        .rsplit_once(NOTE_START)
        .map_or(text, |(report, _)| report);
    text.trim().to_owned()
}

/// The note that ends each comment: who runs the watcher, and that an AI agent writes the review.
fn note(login: &str, agent: &str) -> String {
    format!(
        "{NOTE_START}<sub>An AI agent ({agent}, through the [pull request watcher]({DOCS})) writes \
         this review for @{login}. A maintainer decides whether the pull request merges.</sub>\n"
    )
}

/// The comment that claims `head` at `at`.
pub(crate) fn claim(head: &str, at: u64, login: &str, agent: &str) -> String {
    let marker = Marker {
        head: head.to_owned(),
        state: State::Reviewing,
        at,
        base: None,
    };
    format!(
        "{}\nReviewing `{head}`. This comment changes to the review when it's done.{}",
        marker.line(),
        note(login, agent)
    )
}

/// The comment that holds the review of `head` against `base`, done at `at`.
#[cfg(test)]
pub(crate) fn reviewed(
    head: &str,
    base: &str,
    at: u64,
    report: &str,
    login: &str,
    agent: &str,
) -> String {
    reviewed_with_discussion(
        head,
        base,
        at,
        report,
        login,
        agent,
        &DiscussionCutoffs::default(),
    )
}

/// The review comment and the cutoff for each discussion stream the review received.
pub(crate) fn reviewed_with_discussion(
    head: &str,
    base: &str,
    at: u64,
    report: &str,
    login: &str,
    agent: &str,
    answered: &DiscussionCutoffs,
) -> String {
    let marker = Marker {
        head: head.to_owned(),
        state: State::Answered {
            comments: Some(answered.comments.clone()),
            reviews: Some(answered.reviews.clone()),
        },
        at,
        base: Some(base.to_owned()),
    };
    format!("{}\n{}{}", marker.line(), report.trim(), note(login, agent))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const HEAD: &str = "1111111111111111111111111111111111111111";
    const OLD: &str = "2222222222222222222222222222222222222222";
    const OLDER: &str = "3333333333333333333333333333333333333333";
    const BASE: &str = "4444444444444444444444444444444444444444";
    const HOUR: u64 = 3600;

    /// A comment by a member of the repository.
    fn comment(id: u64, body: String) -> Comment {
        by(id, body, "someone", "MEMBER")
    }

    fn by(id: u64, body: String, login: &str, association: &str) -> Comment {
        Comment {
            id,
            body,
            user: Some(User {
                login: login.to_owned(),
            }),
            author_association: association.to_owned(),
            created_at: String::new(),
            updated_at: None,
            commit_id: None,
            state: None,
        }
    }

    /// A review that a member submitted on `commit`.
    fn submitted(id: u64, body: &str, state: &str, commit: &str) -> Comment {
        Comment {
            commit_id: Some(commit.to_owned()),
            state: Some(state.to_owned()),
            ..comment(id, body.to_owned())
        }
    }

    /// A contribution report of `head`.
    fn report_of(head: &str) -> String {
        format!(
            "### Contribution review: changes needed\n\nReviewed head `{head}` against base `{OLDER}`."
        )
    }

    fn decide_at(comments: &[Comment], now: u64) -> Decision {
        let trust = Trust {
            logins: vec!["Watcher".to_owned()],
        };
        let fits = [BASE.to_owned(), OLDER.to_owned()];
        let reading = Reading {
            now,
            stale: HOUR,
            trust: &trust,
            author: "author",
            decisions: true,
            bases: &fits,
        };
        decide(comments, HEAD, &reading)
    }

    const BEFORE_ANSWER: &str = "2026-12-30T09:59:59Z";
    const ANSWER_TIME: &str = "2026-12-30T10:00:00Z";
    const AFTER_ANSWER: &str = "2026-12-30T10:00:01Z";

    fn marked_review(answered: Option<&str>, posted: &str) -> Comment {
        let mut marker = json!({"head": HEAD, "base": OLDER, "state": "reviewed", "at": 10});
        if let Some(answered) = answered {
            marker["answered"] = json!(answered);
        }
        let body = format!(
            "{OPEN}{marker}{CLOSE}\n{}{}",
            report_of(HEAD),
            note("watcher", "copilot")
        );
        Comment {
            created_at: "2026-12-30T09:00:00Z".to_owned(),
            updated_at: Some(posted.to_owned()),
            ..by(42, body, "watcher", "MEMBER")
        }
    }

    fn decide_after_discussion(comments: &[Comment], head: &str) -> Decision {
        let trust = Trust { logins: Vec::new() };
        let fits = [OLDER.to_owned()];
        let reading = Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
            decisions: true,
            bases: &fits,
        };
        decide_with_discussion(comments, head, &reading, "watcher")
    }

    fn earlier_report() -> Earlier {
        Earlier {
            head: HEAD.to_owned(),
            report: report_of(HEAD),
        }
    }

    #[test]
    fn discussion_keeps_only_maintainer_comments_and_submitted_review_bodies() {
        let comments: Vec<Comment> = serde_json::from_value(json!([
            {"id": 1, "body": "Later answer", "user": {"login": "member"}, "author_association": "MEMBER",
             "created_at": "2026-12-30T10:00:03Z", "updated_at": "2026-12-30T10:00:10Z"},
            {"id": 2, "body": "Review answer", "user": {"login": "owner"}, "author_association": "OWNER",
             "submitted_at": "2026-12-30T10:00:01Z", "state": "COMMENTED", "commit_id": HEAD},
            {"id": 3, "body": "Another answer", "user": {"login": "collaborator"}, "author_association": "COLLABORATOR",
             "created_at": "2026-12-30T10:00:02Z"},
            {"id": 4, "body": "Outsider comment", "user": {"login": "outsider"}, "author_association": "CONTRIBUTOR",
             "created_at": "2026-12-30T10:00:04Z"},
            {"id": 5, "body": "Author comment", "user": {"login": "AuThOr"}, "author_association": "OWNER",
             "created_at": "2026-12-30T10:00:05Z"},
            {"id": 6, "body": "Watcher comment", "user": {"login": "WaTcHeR"}, "author_association": "MEMBER",
             "created_at": "2026-12-30T10:00:06Z"},
            {"id": 7, "body": claim(HEAD, 9, "member", "copilot"), "user": {"login": "member"},
             "author_association": "MEMBER", "created_at": "2026-12-30T10:00:07Z"},
            {"id": 8, "body": report_of(HEAD), "user": {"login": "member"}, "author_association": "MEMBER",
             "created_at": "2026-12-30T10:00:08Z"},
            {"id": 9, "body": "Draft answer", "user": {"login": "owner"}, "author_association": "OWNER",
             "submitted_at": "2026-12-30T10:00:09Z", "state": "PENDING", "commit_id": HEAD},
            {"id": 10, "body": "", "user": {"login": "owner"}, "author_association": "OWNER",
             "submitted_at": "2026-12-30T10:00:11Z", "state": "COMMENTED", "commit_id": HEAD}
        ]))
        .unwrap();
        assert_eq!(
            serde_json::to_value(discussion(&comments, "author", "watcher")).unwrap(),
            json!([
                {"author": "owner", "at": "2026-12-30T10:00:01Z", "body": "Review answer"},
                {"author": "collaborator", "at": "2026-12-30T10:00:02Z", "body": "Another answer"},
                {"author": "member", "at": "2026-12-30T10:00:03Z", "body": "Later answer"}
            ])
        );
    }

    #[test]
    fn a_reviewed_marker_round_trips_answered_and_reads_an_old_marker() {
        let old = r#"<!-- pr-watch {"head":"1111111111111111111111111111111111111111","state":"reviewed","at":10,"base":"4444444444444444444444444444444444444444"} -->"#;
        let answered = r#"<!-- pr-watch {"head":"1111111111111111111111111111111111111111","state":"reviewed","at":10,"base":"4444444444444444444444444444444444444444","answered":"2026-12-30T10:00:00Z"} -->"#;
        let marker_json = |line: &str| -> Value {
            serde_json::from_str(
                line.strip_prefix(OPEN)
                    .unwrap()
                    .strip_suffix(CLOSE)
                    .unwrap(),
            )
            .unwrap()
        };

        let old_marker = Marker::read(old).unwrap();
        assert_eq!(old_marker.head, HEAD);
        assert_eq!(old_marker.state, State::Reviewed);
        assert_eq!(old_marker.at, 10);
        assert_eq!(old_marker.base.as_deref(), Some(BASE));
        let old_json = marker_json(&old_marker.line());
        assert!(old_json.get("answered").is_none());
        assert_eq!(old_json, marker_json(old));

        let answered_marker = Marker::read(answered).unwrap();
        let rendered = answered_marker.line();
        let mut expected = old_json;
        expected["answered"] = json!(ANSWER_TIME);
        assert_eq!(marker_json(&rendered), expected);
        assert_eq!(Marker::read(&rendered), Some(answered_marker));
    }

    #[test]
    fn a_reviewed_marker_round_trips_an_empty_answer_cursor() {
        let report = format!(
            "### Contribution review: no problems found\n\nReviewed head `{HEAD}` against base `{BASE}`."
        );
        let body = reviewed(HEAD, BASE, 10, &report, "watcher", "copilot");
        let marker = Marker::read(&body).unwrap();
        let rendered = marker.line();
        let legacy = r#"<!-- pr-watch {"head":"1111111111111111111111111111111111111111","state":"reviewed","at":10,"base":"4444444444444444444444444444444444444444"} -->"#;
        let legacy_marker = Marker::read(legacy).unwrap();
        let marker_json = |line: &str| -> Value {
            serde_json::from_str(
                line.strip_prefix(OPEN)
                    .unwrap()
                    .strip_suffix(CLOSE)
                    .unwrap(),
            )
            .unwrap()
        };

        assert_eq!(Marker::read(&rendered).as_ref(), Some(&marker));
        assert_eq!(marker_json(&legacy_marker.line()), marker_json(legacy));
        let expected = json!({"head": HEAD, "base": BASE, "at": 10, "state": "reviewed", "answered": "", "answered_reviews": ""});
        assert_eq!(marker_json(body.lines().next().unwrap()), expected);
        assert_eq!(marker_json(&rendered), expected);
        assert_ne!(legacy_marker, marker);
    }

    #[test]
    fn a_reviewed_marker_round_trips_both_answer_cutoffs_and_reads_an_answer_only_marker() {
        let empty = r#"<!-- pr-watch {"head":"1111111111111111111111111111111111111111","state":"reviewed","at":10,"base":"4444444444444444444444444444444444444444","answered":"","answered_reviews":""} -->"#;
        let comments = r#"<!-- pr-watch {"head":"1111111111111111111111111111111111111111","state":"reviewed","at":10,"base":"4444444444444444444444444444444444444444","answered":"2026-12-30T10:00:00Z","answered_reviews":""} -->"#;
        let reviews = r#"<!-- pr-watch {"head":"1111111111111111111111111111111111111111","state":"reviewed","at":10,"base":"4444444444444444444444444444444444444444","answered":"","answered_reviews":"2026-12-30T10:00:00Z"} -->"#;
        let only = r#"<!-- pr-watch {"head":"1111111111111111111111111111111111111111","state":"reviewed","at":10,"base":"4444444444444444444444444444444444444444","answered":"2026-12-30T10:00:00Z"} -->"#;
        let marker_json = |line: &str| -> Value {
            serde_json::from_str(
                line.strip_prefix(OPEN)
                    .unwrap()
                    .strip_suffix(CLOSE)
                    .unwrap(),
            )
            .unwrap()
        };

        let literals = [empty, comments, reviews, only];
        let markers = literals.map(|literal| Marker::read(literal).unwrap());
        for (&literal, marker) in literals.iter().zip(&markers) {
            let rendered = marker.line();
            assert_eq!(marker_json(&rendered), marker_json(literal), "{literal}");
            assert_eq!(Marker::read(&rendered).as_ref(), Some(marker), "{literal}");
        }
        for (index, marker) in markers.iter().enumerate() {
            for other in &markers[index + 1..] {
                assert_ne!(marker, other);
            }
        }
        let only_json = marker_json(&markers[3].line());
        assert!(only_json.get("answered_reviews").is_none(), "{only_json}");
    }

    #[test]
    fn an_answered_review_updates_only_for_strictly_newer_discussion() {
        let answer = Comment {
            created_at: ANSWER_TIME.to_owned(),
            ..comment(43, "The check is required.".to_owned())
        };
        // Older eligible entries before and after the newest one in input order, each no newer
        // than the earliest answered time below, so a cutoff taken from the first or the last
        // entry instead of the newest one skips.
        let older_first = Comment {
            created_at: "2026-12-30T09:59:58Z".to_owned(),
            ..by(44, "Is this covered?".to_owned(), "owner", "OWNER")
        };
        let older_last = Comment {
            created_at: BEFORE_ANSWER.to_owned(),
            ..by(
                45,
                "It is covered.".to_owned(),
                "collaborator",
                "COLLABORATOR",
            )
        };
        for answered in [ANSWER_TIME, AFTER_ANSWER] {
            let comments = [
                marked_review(Some(answered), BEFORE_ANSWER),
                older_first.clone(),
                answer.clone(),
                older_last.clone(),
            ];
            assert_eq!(
                decide_after_discussion(&comments, HEAD),
                Decision::Skip("reviewed"),
                "answered at {answered}"
            );
        }
        let comments = [
            marked_review(Some(BEFORE_ANSWER), AFTER_ANSWER),
            older_first,
            answer,
            older_last,
        ];
        assert_eq!(
            decide_after_discussion(&comments, HEAD),
            Decision::Update {
                id: 42,
                earlier: earlier_report()
            }
        );
    }

    #[test]
    fn an_excluded_newer_entry_does_not_trigger_an_update() {
        let mut comments: Vec<Comment> = serde_json::from_value(json!([
            {"id": 44, "body": "Author comment", "user": {"login": "AuThOr"}, "author_association": "MEMBER",
             "created_at": AFTER_ANSWER},
            {"id": 45, "body": "Watcher comment", "user": {"login": "WaTcHeR"}, "author_association": "MEMBER",
             "created_at": AFTER_ANSWER},
            {"id": 46, "body": "Outsider comment", "user": {"login": "outsider"}, "author_association": "CONTRIBUTOR",
             "created_at": AFTER_ANSWER},
            {"id": 47, "body": claim(OLD, 10, "maintainer", "copilot"), "user": {"login": "maintainer"},
             "author_association": "MEMBER", "created_at": AFTER_ANSWER},
            {"id": 48, "body": report_of(OLD), "user": {"login": "maintainer"},
             "author_association": "MEMBER", "created_at": AFTER_ANSWER},
            {"id": 49, "body": "Draft answer", "user": {"login": "maintainer"}, "author_association": "MEMBER",
             "submitted_at": AFTER_ANSWER, "state": "PENDING", "commit_id": HEAD},
            {"id": 50, "body": "", "user": {"login": "maintainer"}, "author_association": "MEMBER",
             "submitted_at": AFTER_ANSWER, "state": "COMMENTED", "commit_id": HEAD}
        ]))
        .unwrap();
        comments.insert(0, marked_review(Some(ANSWER_TIME), ANSWER_TIME));
        let trust = Trust {
            logins: vec!["outsider".to_owned()],
        };
        let fits = [OLDER.to_owned()];
        let reading = Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
            decisions: true,
            bases: &fits,
        };
        assert_eq!(
            decide_with_discussion(&comments, HEAD, &reading, "watcher"),
            Decision::Skip("reviewed")
        );
    }

    #[test]
    fn an_old_review_uses_its_posted_time_as_the_answer_cutoff() {
        let review = marked_review(None, ANSWER_TIME);
        let mut answer = Comment {
            created_at: BEFORE_ANSWER.to_owned(),
            updated_at: Some(AFTER_ANSWER.to_owned()),
            ..comment(43, "The check is required.".to_owned())
        };
        assert_eq!(
            decide_after_discussion(&[review.clone(), answer.clone()], HEAD),
            Decision::Skip("reviewed")
        );
        ANSWER_TIME.clone_into(&mut answer.created_at);
        assert_eq!(
            decide_after_discussion(&[review.clone(), answer], HEAD),
            Decision::Skip("reviewed")
        );
        let answer: Comment = serde_json::from_value(json!({
            "id": 44, "body": "The check also runs on main.", "user": {"login": "someone"},
            "author_association": "MEMBER", "submitted_at": AFTER_ANSWER,
            "state": "COMMENTED", "commit_id": HEAD
        }))
        .unwrap();
        assert_eq!(
            decide_after_discussion(&[review, answer], HEAD),
            Decision::Update {
                id: 42,
                earlier: earlier_report()
            }
        );
    }

    #[test]
    fn only_the_signed_in_watcher_can_update_its_review_and_a_new_head_is_reviewed_normally() {
        let mut review = marked_review(None, BEFORE_ANSWER);
        let answer = Comment {
            created_at: ANSWER_TIME.to_owned(),
            ..comment(43, "The check is required.".to_owned())
        };
        "other-reviewer".clone_into(&mut review.user.as_mut().unwrap().login);
        assert_eq!(
            decide_after_discussion(&[review.clone(), answer.clone()], HEAD),
            Decision::Skip("reviewed")
        );
        "watcher".clone_into(&mut review.user.as_mut().unwrap().login);
        let comments = [review, answer];
        assert_eq!(
            decide_after_discussion(&comments, OLD),
            Decision::Review {
                earlier: Some(earlier_report())
            }
        );
        assert_eq!(
            decide_after_discussion(&comments, HEAD),
            Decision::Update {
                id: 42,
                earlier: earlier_report()
            }
        );
    }

    #[test]
    fn a_marker_reads_back_from_the_comment_it_starts() {
        let body = claim(HEAD, 100, "reviewer", "copilot");
        assert_eq!(
            Marker::read(&body),
            Some(Marker {
                head: HEAD.to_owned(),
                state: State::Reviewing,
                at: 100,
                base: None
            })
        );
        assert_eq!(Marker::read("Looks good to me."), None);
        assert_eq!(Marker::read(&format!("Quoted:\n{body}")), None);
        assert_eq!(Marker::read("<!-- pr-watch {\"head\":1} -->"), None);
        let short = "<!-- pr-watch {\"head\":\"main\",\"state\":\"reviewed\",\"at\":1} -->";
        assert_eq!(Marker::read(short), None);
    }

    #[test]
    fn an_unclaimed_head_is_reviewed() {
        let comments = [comment(1, "Thanks!".to_owned())];
        assert_eq!(
            decide_at(&comments, 1000),
            Decision::Review { earlier: None }
        );
    }

    #[test]
    fn a_fresh_claim_or_a_review_of_the_head_skips_it() {
        let now = 10 * HOUR;
        let fresh = [comment(1, claim(HEAD, now - HOUR + 1, "a", "copilot"))];
        assert_eq!(decide_at(&fresh, now), Decision::Skip("claimed"));
        let report = "### Contribution review: no problems found";
        let done = [comment(1, reviewed(HEAD, BASE, 0, report, "a", "claude"))];
        assert_eq!(decide_at(&done, now), Decision::Skip("reviewed"));
    }

    #[test]
    fn a_stale_claim_is_taken_over() {
        let now = 10 * HOUR;
        let stale = [comment(1, claim(HEAD, now - HOUR, "a", "copilot"))];
        assert_eq!(decide_at(&stale, now), Decision::Review { earlier: None });
    }

    #[test]
    fn a_claim_dated_ahead_of_the_clock_holds_only_within_the_skew() {
        let now = 10 * HOUR;
        let near = [comment(1, claim(HEAD, now + SKEW, "a", "copilot"))];
        assert_eq!(decide_at(&near, now), Decision::Skip("claimed"));
        let far = [comment(1, claim(HEAD, now + SKEW + 1, "a", "copilot"))];
        assert_eq!(decide_at(&far, now), Decision::Review { earlier: None });
    }

    #[test]
    fn the_pull_request_authors_markers_dont_count() {
        let report = "### Contribution review: no problems found";
        let body = reviewed(HEAD, BASE, 0, report, "a", "copilot");
        let theirs = [by(1, body, "Author", "MEMBER")];
        assert_eq!(decide_at(&theirs, 10), Decision::Review { earlier: None });
    }

    #[test]
    fn a_claim_of_another_head_doesnt_hold_this_one() {
        let now = 10 * HOUR;
        let other = [comment(1, claim(OLD, now, "a", "copilot"))];
        assert_eq!(decide_at(&other, now), Decision::Review { earlier: None });
    }

    #[test]
    fn only_trusted_authors_markers_count() {
        let report = "### Contribution review: no problems found";
        let body = reviewed(HEAD, BASE, 0, report, "a", "copilot");
        let outsider = [by(1, body.clone(), "outsider", "CONTRIBUTOR")];
        assert_eq!(decide_at(&outsider, 10), Decision::Review { earlier: None });
        let anonymous = [Comment {
            user: None,
            author_association: "NONE".to_owned(),
            ..comment(1, body.clone())
        }];
        assert_eq!(
            decide_at(&anonymous, 10),
            Decision::Review { earlier: None }
        );
        for association in ["OWNER", "MEMBER", "COLLABORATOR"] {
            let trusted = [by(1, body.clone(), "maintainer", association)];
            assert_eq!(decide_at(&trusted, 10), Decision::Skip("reviewed"));
        }
        let listed = [by(1, body, "watcher", "NONE")];
        assert_eq!(decide_at(&listed, 10), Decision::Skip("reviewed"));
    }

    #[test]
    fn the_newest_review_of_another_head_is_the_earlier_review() {
        let first = "### Contribution review: changes needed\n\nFirst.";
        let second = "### Contribution review: changes needed\n\nSecond.";
        let comments = [
            comment(1, reviewed(OLDER, BASE, 5, first, "a", "copilot")),
            comment(2, reviewed(OLD, BASE, 9, second, "b", "claude")),
            comment(3, "A person's comment.".to_owned()),
        ];
        assert_eq!(
            decide_at(&comments, 10),
            Decision::Review {
                earlier: Some(Earlier {
                    head: OLD.to_owned(),
                    report: second.to_owned()
                })
            }
        );
    }

    #[test]
    fn an_earlier_claim_outranks_mine_and_a_later_one_doesnt() {
        let trust = Trust { logins: Vec::new() };
        let fits = [BASE.to_owned(), OLDER.to_owned()];
        let reading = Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
            decisions: true,
            bases: &fits,
        };
        let comments = [
            comment(4, claim(HEAD, 9, "a", "copilot")),
            comment(5, claim(HEAD, 10, "b", "claude")),
            comment(6, claim(HEAD, 10, "c", "copilot")),
        ];
        assert!(outranked(&comments, HEAD, 5, &reading));
        assert!(!outranked(&comments, HEAD, 4, &reading));
    }

    #[test]
    fn only_a_trusted_newer_report_of_the_head_supersedes_mine() {
        let trust = Trust { logins: Vec::new() };
        let fits = [BASE.to_owned(), OLDER.to_owned()];
        let reading = Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
            decisions: true,
            bases: &fits,
        };
        let (before, posted, after) = (
            "2026-12-30T09:59:59Z",
            "2026-12-30T10:00:00Z",
            "2026-12-30T10:00:01Z",
        );
        let report = |head: &str| {
            format!(
                "### Contribution review: changes needed\n\nReviewed head `{head}` against base `{OLDER}`."
            )
        };
        let prefixed = format!("Human review required\r\n\r\n{}", report(HEAD));
        for (id, body, login, association, at, expected) in [
            (6, report(HEAD), "someone", "MEMBER", after, true),
            (6, prefixed, "someone", "MEMBER", after, true),
            (6, report(HEAD), "someone", "MEMBER", posted, true),
            (6, report(HEAD), "someone", "MEMBER", before, false),
            (5, report(HEAD), "someone", "MEMBER", posted, false),
            (6, report(OLD), "someone", "MEMBER", after, false),
            (
                6,
                claim(HEAD, 9, "a", "copilot"),
                "someone",
                "MEMBER",
                after,
                false,
            ),
            (6, report(HEAD), "stranger", "NONE", after, false),
            (6, report(HEAD), "Author", "MEMBER", after, false),
        ] {
            let mut comment = by(id, body, login, association);
            at.clone_into(&mut comment.created_at);
            let found = superseded(std::slice::from_ref(&comment), HEAD, 5, posted, &reading);
            assert_eq!(found, expected, "{comment:?}");
        }
    }

    #[test]
    fn a_report_counts_only_for_the_head_it_names() {
        let trust = Trust { logins: Vec::new() };
        let fits = [BASE.to_owned(), OLDER.to_owned()];
        let reading = Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
            decisions: true,
            bases: &fits,
        };
        let longer = format!("{HEAD}0");
        let short = &HEAD[..12];
        let line =
            |head: &str, base: &str| format!("Reviewed head `{head}` against base `{base}`.");
        for (read, commit, expected) in [
            ("It adds a thing.".to_owned(), Some(HEAD), false),
            ("It adds a thing.".to_owned(), None, false),
            (line(HEAD, OLDER), Some(OLD), true),
            (line(HEAD, OLDER), None, true),
            (line(OLD, OLDER), Some(HEAD), false),
            (line(&longer, OLDER), Some(HEAD), false),
            (line(short, OLDER), Some(HEAD), false),
            (line(HEAD, short), Some(HEAD), false),
            (format!("Reviewed head `{HEAD}`."), Some(HEAD), false),
        ] {
            let body = format!("### Contribution review: changes needed\n\n{read}");
            let mut review = by(6, body, "someone", "MEMBER");
            review.commit_id = commit.map(str::to_owned);
            let found = superseded(std::slice::from_ref(&review), HEAD, 5, "", &reading);
            assert_eq!(found, expected, "{review:?}");
        }
    }

    #[test]
    fn only_an_edited_claim_dates_from_its_edit() {
        let (created, edited) = ("2026-12-30T09:59:59Z", "2026-12-30T10:00:01Z");
        let review = reviewed(HEAD, BASE, 9, "The report.", "a", "copilot");
        for (body, updated, expected) in [
            (review.clone(), Some(edited), edited),
            (review, None, created),
            (claim(HEAD, 9, "a", "copilot"), Some(edited), created),
            ("The report.".to_owned(), Some(edited), created),
        ] {
            let mut comment = by(6, body, "someone", "MEMBER");
            created.clone_into(&mut comment.created_at);
            comment.updated_at = updated.map(str::to_owned);
            assert_eq!(comment.posted(), expected, "{comment:?}");
        }
    }

    #[test]
    fn a_report_starts_at_the_first_heading() {
        let line = |head: &str| format!("Reviewed head `{head}` against base `{OLDER}`.");
        let report = "### Contribution review: changes needed\n\nIt adds a thing.";
        // `between` stands above the report's own line, and `LINE` in it names another head.
        for (before, between, after, expected) in [
            ("", "", "", true),
            ("Human review required: Decide.\r\n\r\n", "", "", true),
            (
                "<!-- a marker -->\nThanks.\n\n#12 is fixed.\n\n",
                "",
                "",
                true,
            ),
            (
                "See <https://example.com>:\n\n<https://example.com>\n\n",
                "",
                "",
                true,
            ),
            ("Run this:\n\n    # a comment\n\n", "", "", true),
            ("```sh\n# a comment\n```\n\n", "", "", true),
            // The line under another heading isn't in the report's header.
            ("", "\n\n### Checks", "", false),
            ("", "", "\n\n### Checks\n\nLINE", true),
            ("", "\n\nLINE", "", false),
            // Neither is one that another block holds.
            ("", "\n\n```text\nLINE\n```", "", true),
            ("", "\n\n    LINE", "", true),
            ("", "\n\n<!--\nLINE\n-->", "", true),
            ("", "\n\n<!--\n\nLINE\n\n-->", "", true),
            ("", "\n\n<div>\nLINE\n</div>", "", true),
            ("", "\n\n> LINE", "", true),
            ("", "\n\n- LINE", "", true),
            ("", "\n\n1. Item\n\n   LINE", "", true),
            ("", "\n\n[^1]: LINE", "", true),
            ("", "\n\n| Head |\n|---|\n| LINE |", "", true),
            ("", "\n\n[head]: # (\nLINE\n)", "", true),
            ("", " <!--\nLINE\n-->", "", true),
            ("For example:\n\n```markdown\n", "", "\n```", false),
            ("For example:\n\n~~~\n", "", "\n~~~", false),
            ("<pre>\n", "", "\n</pre>", false),
            ("<!--\n", "", "\n-->", false),
            ("> ", "", "", false),
            ("> ### Contribution review: ready\n\n", "", "", true),
            ("Status\n---\n\n", "", "", true),
            ("- # Item\n\n", "", "", true),
            ("", "\n\n> ### Old", "", true),
            ("### Status\n\n", "", "", false),
        ] {
            let body = format!("{before}{report}{between}\n\nOWN{after}")
                .replace("LINE", &line(OLD))
                .replace("OWN", &line(HEAD));
            let mut review = by(6, body, "someone", "MEMBER");
            review.commit_id = Some(HEAD.to_owned());
            assert_eq!(
                review.reported() == Some((HEAD, OLDER)),
                expected,
                "{review:?}"
            );
        }
    }

    #[test]
    fn anyones_review_of_the_head_skips_it() {
        let report = report_of(HEAD);
        let heading = "### Contribution review: changes needed\n\nFix this.";
        let skip = Decision::Skip("reviewed");
        let decided = Decision::Skip("decided");
        let review = Decision::Review { earlier: None };
        for (found, expected) in [
            (comment(1, report.clone()), &skip),
            (submitted(1, "", "APPROVED", HEAD), &decided),
            (
                submitted(1, "Fix this.", "CHANGES_REQUESTED", HEAD),
                &decided,
            ),
            (submitted(1, "", "DISMISSED", HEAD), &review),
            (submitted(1, &report, "DISMISSED", HEAD), &review),
            // A report that names no head is a decision like any other.
            (submitted(1, heading, "CHANGES_REQUESTED", HEAD), &decided),
            (submitted(1, heading, "COMMENTED", HEAD), &review),
            (submitted(1, &report, "COMMENTED", HEAD), &skip),
            // The report says which head it read, whatever the review was submitted on.
            (submitted(1, &report, "APPROVED", OLD), &skip),
            (submitted(1, "A question.", "COMMENTED", HEAD), &review),
            (submitted(1, "", "APPROVED", OLD), &review),
            (submitted(1, &report, "PENDING", HEAD), &review),
            (comment(1, "Looks good to me.".to_owned()), &review),
            (by(1, report.clone(), "author", "MEMBER"), &review),
            (by(1, report.clone(), "stranger", "NONE"), &review),
        ] {
            let decision = decide_at(std::slice::from_ref(&found), 10);
            assert_eq!(&decision, expected, "{found:?}");
        }
    }

    /// A marker whose head or base isn't a full SHA names no base and no earlier review.
    #[test]
    fn a_marker_names_only_full_shas() {
        let trust = Trust { logins: Vec::new() };
        let reading = Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
            decisions: true,
            bases: &[],
        };
        let found = [comment(
            1,
            reviewed(HEAD, "main", 5, "No line.", "a", "copilot"),
        )];
        assert_eq!(bases(&found, HEAD, &reading), Vec::<String>::new());
        assert!(!reviewed_already(&found, HEAD, &reading));
        let found = [comment(
            1,
            reviewed("main", BASE, 5, "No line.", "a", "copilot"),
        )];
        let decision = decide(&found, HEAD, &reading);
        assert_eq!(decision, Decision::Review { earlier: None });
    }

    /// A review of the head against a base that no longer fits holds nothing off and is the earlier
    /// review. One that names no base still counts.
    #[test]
    fn a_review_against_another_base_doesnt_hold_the_head() {
        let trust = Trust { logins: Vec::new() };
        let reading = |bases| Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
            decisions: true,
            bases,
        };
        let report = report_of(HEAD);
        let old_marker =
            format!("<!-- pr-watch {{\"head\":\"{HEAD}\",\"state\":\"reviewed\",\"at\":5}} -->\n");
        let fits = [OLDER.to_owned()];
        for (body, base) in [
            (report.clone(), Some(OLDER)),
            (format!("{old_marker}{report}"), Some(OLDER)),
            (format!("{old_marker}No line."), None),
            // The marker says what the watcher compared, whatever the report's line says.
            (reviewed(HEAD, BASE, 5, &report, "a", "copilot"), Some(BASE)),
        ] {
            let found = [comment(1, body)];
            let named: Vec<String> = base.iter().map(|base| (*base).to_owned()).collect();
            assert_eq!(bases(&found, HEAD, &reading(&[])), named);
            assert_eq!(bases(&found, OLD, &reading(&[])), Vec::<String>::new());
            let holds = base != Some(BASE);
            assert_eq!(reviewed_already(&found, HEAD, &reading(&fits)), holds);
            if !holds {
                let Decision::Review { earlier } = decide(&found, HEAD, &reading(&fits)) else {
                    panic!("{found:?}");
                };
                assert_eq!(earlier.unwrap().head, HEAD);
            }
        }
    }

    #[test]
    fn a_report_of_another_head_is_the_earlier_review_whoever_posted_it() {
        let at = |mut comment: Comment, time: &str| {
            time.clone_into(&mut comment.created_at);
            comment
        };
        let watcher = "### Contribution review: changes needed\n\nFrom a watcher.";
        let theirs = report_of(OLD);
        let mut comments = vec![
            at(
                submitted(9, &theirs, "CHANGES_REQUESTED", HEAD),
                "2026-12-30T10:00:01Z",
            ),
            at(
                comment(80, reviewed(OLDER, BASE, 9, watcher, "a", "copilot")),
                "2026-12-30T10:00:00Z",
            ),
            // A decision without a report leaves a re-review nothing to check.
            at(submitted(10, "", "APPROVED", OLDER), "2026-12-30T10:00:02Z"),
            at(comment(81, report_of("main")), "2026-12-30T10:00:03Z"),
        ];
        let earlier = |head: &str, report: &str| Decision::Review {
            earlier: Some(Earlier {
                head: head.to_owned(),
                report: report.to_owned(),
            }),
        };
        assert_eq!(decide_at(&comments, 10), earlier(OLD, &theirs));
        // An edit, such as a fixed typo, doesn't make an older review the newest.
        comments[1].updated_at = Some("2026-12-30T10:00:09Z".to_owned());
        assert_eq!(decide_at(&comments, 10), earlier(OLD, &theirs));
        comments[1].created_at = "2026-12-30T10:00:02Z".to_owned();
        assert_eq!(decide_at(&comments, 10), earlier(OLDER, watcher));
    }

    #[test]
    fn a_submitted_review_outranks_a_claim_whatever_its_id() {
        let trust = Trust { logins: Vec::new() };
        let fits = [BASE.to_owned(), OLDER.to_owned()];
        let reading = Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
            decisions: true,
            bases: &fits,
        };
        for (commit, expected) in [(HEAD, true), (OLD, false)] {
            let review = submitted(9, "", "APPROVED", commit);
            assert_eq!(outranked(&[review], HEAD, 5, &reading), expected);
        }
        let later = comment(9, report_of(HEAD));
        assert!(outranked(&[later], HEAD, 5, &reading));
        let later = comment(9, claim(HEAD, 9, "a", "copilot"));
        assert!(!outranked(&[later], HEAD, 5, &reading));
    }

    #[test]
    fn a_decision_without_a_report_can_be_passed_over() {
        let trust = Trust { logins: Vec::new() };
        let fits = [BASE.to_owned()];
        let mut reading = Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
            decisions: true,
            bases: &fits,
        };
        let found = [submitted(1, "", "APPROVED", HEAD)];
        assert_eq!(decide(&found, HEAD, &reading), Decision::Skip("decided"));
        assert!(!reviewed_already(&found, HEAD, &reading));
        reading.decisions = false;
        let review = Decision::Review { earlier: None };
        assert_eq!(decide(&found, HEAD, &reading), review);
    }
}
