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
use crate::answer::Answer;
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

/// The start of the note that ends each comment.
const NOTE_START: &str = "\n\n---\n";

/// The watcher's documentation.
const DOCS: &str = "https://github.com/Azure/double/blob/main/docs/factory/pr-watch.md";

/// Where the watcher is in a head's review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum State {
    /// A watcher claimed the head and is reviewing it.
    Reviewing,
    /// The comment holds the head's review.
    Reviewed,
}

/// What a marker line records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Marker {
    pub(crate) head: String,
    pub(crate) state: State,
    pub(crate) at: u64,
    /// When the newest maintainer comment that the review considered was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) answered: Option<String>,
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
        let sha = marker.head.len() == 40 && marker.head.bytes().all(|b| b.is_ascii_hexdigit());
        sha.then_some(marker)
    }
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
    /// The head a review was submitted on, which can be newer than the head it read. A comment has
    /// none.
    #[serde(default)]
    pub(crate) commit_id: Option<String>,
}

impl Comment {
    /// When the comment's review was posted. A watcher edits its claim into the review, and only
    /// the marker of such a comment says `reviewed`, so that review dates from the edit. Any other
    /// review dates from when it was created, because a later edit, such as a fixed typo, doesn't
    /// make it a newer review.
    fn posted(&self) -> &str {
        let edited = self.updated_at.as_deref().filter(|_| {
            Marker::read(&self.body).is_some_and(|marker| marker.state == State::Reviewed)
        });
        edited.unwrap_or(&self.created_at)
    }

    /// Whether the comment holds a contribution report of `head`. The report's `Reviewed head`
    /// paragraph says which head it read. Only a submitted review without that paragraph counts for
    /// the head it was submitted on.
    fn reports(&self, head: &str) -> bool {
        header(&self.body).is_some_and(|paragraphs| {
            paragraphs
                .iter()
                .find_map(|paragraph| paragraph.strip_prefix(REVISION))
                .map_or(self.commit_id.as_deref() == Some(head), |read| {
                    read.strip_prefix(head)
                        .is_some_and(|rest| rest.starts_with('`'))
                })
        })
    }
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

    /// Whether GitHub's `association` is a maintainer's.
    pub(crate) fn maintains(association: &str) -> bool {
        Self::ASSOCIATIONS.contains(&association)
    }

    fn trusts(&self, comment: &Comment) -> bool {
        self.trusts_author(comment.user.as_ref(), &comment.author_association)
    }

    /// Whether `user`, whom GitHub gives `association` with the repository, is trusted.
    pub(crate) fn trusts_author(&self, user: Option<&User>, association: &str) -> bool {
        Self::maintains(association)
            || user.is_some_and(|user| {
                self.logins
                    .iter()
                    .any(|login| login.eq_ignore_ascii_case(&user.login))
            })
    }
}

/// An earlier review of another head, which a re-review checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Earlier {
    pub(crate) head: String,
    /// The review's report, without the marker line and the closing note.
    pub(crate) report: String,
    /// Maintainers' comments to apply to a review of the same head, or none for an earlier head.
    pub(crate) answers: Vec<Answer>,
}

/// Whether to review a pull request's head now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Another watcher reviewed or is reviewing the head.
    Skip(&'static str),
    /// Review the head, as a re-review of `earlier` when it's given.
    Review { earlier: Option<Earlier> },
}

/// What a watcher reads from the comments: when it reads them, how old a claim may be before
/// another watcher takes the head over, whose markers it reads, and the pull request's author,
/// whose markers it doesn't.
pub(crate) struct Reading<'a> {
    pub(crate) now: u64,
    pub(crate) stale: u64,
    pub(crate) trust: &'a Trust,
    pub(crate) author: &'a str,
}

impl Reading<'_> {
    /// Whether the watcher reads `comment`: a trusted author wrote it, who isn't the pull
    /// request's author.
    pub(crate) fn reads(&self, comment: &Comment) -> bool {
        self.trust.trusts(comment)
            && !comment
                .user
                .as_ref()
                .is_some_and(|user| user.login.eq_ignore_ascii_case(self.author))
    }
}

/// Decides from the pull request's `comments` whether to review `head`. A claim of the head
/// that is `stale` seconds old or older is taken over: its watcher stopped, or its run took
/// longer than any run should. A claim dated more than `SKEW` ahead of `now` doesn't count. The
/// earlier review is the newest review of another head.
pub(crate) fn decide(comments: &[Comment], head: &str, reading: &Reading<'_>) -> Decision {
    let Reading { now, stale, .. } = *reading;
    let markers: Vec<(Marker, &Comment)> = comments
        .iter()
        .filter(|comment| reading.reads(comment))
        .filter_map(|comment| Marker::read(&comment.body).map(|marker| (marker, comment)))
        .collect();
    let mut claimed = false;
    for (marker, _) in markers.iter().filter(|(marker, _)| marker.head == head) {
        match marker.state {
            State::Reviewed => return Decision::Skip("reviewed"),
            State::Reviewing => {
                claimed |=
                    marker.at <= now.saturating_add(SKEW) && now.saturating_sub(marker.at) < stale;
            }
        }
    }
    if claimed {
        return Decision::Skip("claimed");
    }
    let earlier = markers
        .iter()
        .filter(|(marker, _)| marker.head != head && marker.state == State::Reviewed)
        .max_by_key(|(marker, comment)| (marker.at, comment.id))
        .map(|(marker, comment)| Earlier {
            head: marker.head.clone(),
            report: report(&comment.body),
            answers: Vec::new(),
        });
    Decision::Review { earlier }
}

/// Whether, after a watcher posted its claim `mine`, an earlier comment already reviews or
/// claims `head`, so the watcher withdraws its claim. A later claim doesn't count: its watcher
/// withdraws instead.
pub(crate) fn outranked(
    comments: &[Comment],
    head: &str,
    mine: u64,
    reading: &Reading<'_>,
) -> bool {
    let earlier: Vec<Comment> = comments
        .iter()
        .filter(|comment| comment.id < mine)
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
            && comment.reports(head)
    })
}

/// Whether `body` holds a contribution report.
pub(crate) fn is_report(body: &str) -> bool {
    header(body).is_some()
}

/// The report in a review comment's `body`: the text between the marker line and the note.
pub(crate) fn report(body: &str) -> String {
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
        answered: None,
    };
    format!(
        "{}\nReviewing `{head}`. This comment changes to the review when it's done.{}",
        marker.line(),
        note(login, agent)
    )
}

/// The comment that holds the review of `head`, done at `at`, which considered maintainer
/// comments up to `answered`.
pub(crate) fn reviewed(
    head: &str,
    at: u64,
    answered: Option<String>,
    report: &str,
    login: &str,
    agent: &str,
) -> String {
    let marker = Marker {
        head: head.to_owned(),
        state: State::Reviewed,
        at,
        answered,
    };
    format!("{}\n{}{}", marker.line(), report.trim(), note(login, agent))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "1111111111111111111111111111111111111111";
    const OLD: &str = "2222222222222222222222222222222222222222";
    const OLDER: &str = "3333333333333333333333333333333333333333";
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
        }
    }

    fn decide_at(comments: &[Comment], now: u64) -> Decision {
        let trust = Trust {
            logins: vec!["Watcher".to_owned()],
        };
        let reading = Reading {
            now,
            stale: HOUR,
            trust: &trust,
            author: "author",
        };
        decide(comments, HEAD, &reading)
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
                answered: None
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
        let done = [comment(1, reviewed(HEAD, 0, None, report, "a", "claude"))];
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
        let body = reviewed(HEAD, 0, None, report, "a", "copilot");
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
        let body = reviewed(HEAD, 0, None, report, "a", "copilot");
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
            comment(1, reviewed(OLDER, 5, None, first, "a", "copilot")),
            comment(2, reviewed(OLD, 9, None, second, "b", "claude")),
            comment(3, "A person's comment.".to_owned()),
        ];
        assert_eq!(
            decide_at(&comments, 10),
            Decision::Review {
                earlier: Some(Earlier {
                    head: OLD.to_owned(),
                    report: second.to_owned(),
                    answers: Vec::new()
                })
            }
        );
    }

    #[test]
    fn an_earlier_claim_outranks_mine_and_a_later_one_doesnt() {
        let trust = Trust { logins: Vec::new() };
        let reading = Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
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
        let reading = Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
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
    fn a_review_without_its_head_line_counts_for_the_head_it_was_submitted_on() {
        let trust = Trust { logins: Vec::new() };
        let reading = Reading {
            now: 10,
            stale: HOUR,
            trust: &trust,
            author: "author",
        };
        let longer = format!("{HEAD}0");
        for (line, commit, expected) in [
            (None, Some(HEAD), true),
            (None, Some(OLD), false),
            (None, None, false),
            (Some(HEAD), Some(OLD), true),
            (Some(OLD), Some(HEAD), false),
            (Some(longer.as_str()), Some(HEAD), false),
        ] {
            let read = line.map_or_else(
                || "It adds a thing.".to_owned(),
                |head| format!("Reviewed head `{head}` against base `{OLDER}`."),
            );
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
        let review = reviewed(HEAD, 9, None, "The report.", "a", "copilot");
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
        let report = "### Contribution review: changes needed\n\nIt adds a thing.";
        for (before, after, expected) in [
            ("", "", true),
            ("Human review required: Decide.\r\n\r\n", "", true),
            ("<!-- a marker -->\nThanks.\n\n#12 is fixed.\n\n", "", true),
            (
                "See <https://example.com>:\n\n<https://example.com>\n\n",
                "",
                true,
            ),
            ("Run this:\n\n    # a comment\n\n", "", true),
            ("```sh\n# a comment\n```\n\n", "", true),
            // The line under another heading isn't in the report's header.
            ("", "\n\n### Checks\n\nReviewed head `0`", true),
            ("", "\n\nReviewed head `0`", false),
            // Neither is one that another block holds.
            ("", "\n\n```text\nReviewed head `0`\n```", true),
            ("", "\n\n    Reviewed head `0`", true),
            ("", "\n\n<!--\nReviewed head `0`\n-->", true),
            ("", "\n\n<!--\n\nReviewed head `0`\n\n-->", true),
            ("", "\n\n<div>\nReviewed head `0`\n</div>", true),
            ("", "\n\n> Reviewed head `0`", true),
            ("", "\n\n- Reviewed head `0`", true),
            ("", "\n\n1. Item\n\n   Reviewed head `0`", true),
            ("", "\n\n[^1]: Reviewed head `0`", true),
            ("", "\n\n| Head |\n|---|\n| Reviewed head `0` |", true),
            ("", "\n\n[head]: # (\nReviewed head `0`\n)", true),
            ("", " <!--\nReviewed head `0`\n-->", true),
            ("For example:\n\n```markdown\n", "\n```", false),
            ("For example:\n\n~~~\n", "\n~~~", false),
            ("<pre>\n", "\n</pre>", false),
            ("<!--\n", "\n-->", false),
            ("> ", "", false),
            ("> ### Contribution review: ready\n\n", "", true),
            ("Status\n---\n\n", "", true),
            ("- # Item\n\n", "", true),
            ("", "\n\n> ### Old\n\nReviewed head `0`", false),
            ("### Status\n\n", "", false),
        ] {
            let body = format!("{before}{report}{after}");
            let mut review = by(6, body, "someone", "MEMBER");
            review.commit_id = Some(HEAD.to_owned());
            assert_eq!(review.reports(HEAD), expected, "{review:?}");
        }
    }
}
