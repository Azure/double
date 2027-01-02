//! What a pull request needs, read from what GitHub says about it. Nothing here runs a program,
//! so each rule is tested on its own.
//!
//! Anyone can comment on a pull request, so the fixer reads only the comments and reviews of
//! trusted authors, as the pull request watcher does: the repository's owners, members, and
//! collaborators, and the signed-in author.
use crate::claim::{Comment, Trust};
use crate::clock;
use std::collections::BTreeMap;

/// How long a pull request goes without a commit, or a comment or review by a trusted author,
/// before the fixer takes it, so it doesn't race its author or another agent.
pub(crate) const QUIET: u64 = 20 * 60;

/// The result of a contribution report that asks for changes.
const CHANGES: &str = "changes needed";

/// How the human review gate's request for changes starts. It asks a maintainer other than the
/// author to approve, so it's not a finding.
const GATE: &str = "Human review required";

/// An open pull request, with its latest commit, comments, and reviews.
#[derive(Debug, Default)]
pub(crate) struct Pull {
    pub(crate) number: u64,
    pub(crate) is_draft: bool,
    pub(crate) head: String,
    pub(crate) mergeable: String,
    pub(crate) merge_state_status: String,
    /// When the head was committed, in seconds since the Unix epoch.
    pub(crate) committed: u64,
    /// Its comments and submitted reviews, oldest first.
    pub(crate) notes: Vec<Comment>,
}

/// What a pull request needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Work {
    /// It doesn't merge with its base.
    Conflict,
    /// A check failed.
    FailedCi,
    /// A trusted review of its head asks for changes, and its author hasn't answered.
    Findings,
    Ok,
}

impl Work {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Conflict => "conflict",
            Self::FailedCi => "failed-ci",
            Self::Findings => "findings",
            Self::Ok => "ok",
        }
    }
}

/// The time GitHub gives `note`, in seconds since the Unix epoch, or 0.
pub(crate) fn at(note: &Comment) -> u64 {
    clock::instant(&note.created_at).unwrap_or(0)
}

pub(crate) fn by(note: &Comment, login: &str) -> bool {
    note.user
        .as_ref()
        .is_some_and(|user| user.login.eq_ignore_ascii_case(login))
}

impl Pull {
    /// The comments and submitted reviews of trusted authors.
    pub(crate) fn trusted<'a>(&'a self, trust: &'a Trust) -> impl Iterator<Item = &'a Comment> {
        self.notes.iter().filter(|note| {
            note.state.as_deref() != Some("PENDING")
                && trust.trusts_author(note.user.as_ref(), &note.author_association)
        })
    }
}

/// Whether the pull request doesn't merge with its base.
pub(crate) fn conflict(pull: &Pull) -> bool {
    pull.mergeable == "CONFLICTING" || pull.merge_state_status == "DIRTY"
}

/// What the pull request of `author` needs, when `failed` says whether a check failed.
pub(crate) fn classify(pull: &Pull, author: &str, trust: &Trust, failed: bool) -> Work {
    if conflict(pull) {
        Work::Conflict
    } else if failed {
        Work::FailedCi
    } else if findings(pull, author, trust) {
        Work::Findings
    } else {
        Work::Ok
    }
}

/// Whether the latest trusted contribution report of the head asks for changes, or a trusted
/// reviewer's request for changes stands, and `author` hasn't commented or reviewed since. A
/// reviewer's request stands when it's their latest review that approves, requests changes, or
/// was dismissed. The human review gate's request asks a maintainer to approve, not the author to
/// change anything, so it's not a finding.
fn findings(pull: &Pull, author: &str, trust: &Trust) -> bool {
    let reported = pull
        .trusted(trust)
        .filter_map(|note| Some((note, note.reported()?)))
        .filter(|(_, (head, _, _))| *head == pull.head)
        .max_by_key(|(note, _)| at(note))
        .filter(|(_, (_, _, result))| result.starts_with(CHANGES))
        .map(|(note, _)| at(note));
    let mut decided: BTreeMap<String, &Comment> = BTreeMap::new();
    for note in pull.trusted(trust) {
        let decisive = matches!(
            note.state.as_deref(),
            Some("APPROVED" | "CHANGES_REQUESTED" | "DISMISSED")
        );
        if let Some(user) = note.user.as_ref().filter(|_| decisive && !by(note, author)) {
            decided.insert(user.login.to_lowercase(), note);
        }
    }
    let requested = decided
        .values()
        .filter(|note| {
            note.state.as_deref() == Some("CHANGES_REQUESTED")
                && !note.body.trim_start().starts_with(GATE)
        })
        .map(|note| at(note))
        .max();
    let Some(since) = reported.max(requested) else {
        return false;
    };
    !pull
        .notes
        .iter()
        .any(|note| by(note, author) && at(note) > since)
}

/// The time of the pull request's latest commit, or comment or review by a trusted author, in
/// seconds since the Unix epoch.
pub(crate) fn last_activity(pull: &Pull, trust: &Trust) -> u64 {
    pull.trusted(trust)
        .map(at)
        .chain([pull.committed])
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::claim::User;

    const HEAD: &str = "1111111111111111111111111111111111111111";
    const OLD: &str = "2222222222222222222222222222222222222222";
    const BASE: &str = "3333333333333333333333333333333333333333";
    const AUTHOR: &str = "author";

    fn trust() -> Trust {
        Trust {
            logins: vec![AUTHOR.to_owned()],
        }
    }

    /// A comment by `login`, whose association with the repository is `association`, at `at`.
    pub(crate) fn note(login: &str, association: &str, at: &str, body: &str) -> Comment {
        Comment {
            id: 1,
            body: body.to_owned(),
            user: Some(User {
                login: login.to_owned(),
            }),
            author_association: association.to_owned(),
            created_at: at.to_owned(),
            updated_at: None,
            commit_id: None,
            state: None,
        }
    }

    fn review(login: &str, at: &str, state: &str, body: &str) -> Comment {
        Comment {
            commit_id: Some(HEAD.to_owned()),
            state: Some(state.to_owned()),
            ..note(login, "MEMBER", at, body)
        }
    }

    fn report(result: &str, head: &str) -> String {
        format!(
            "### Contribution review: {result}\n\nReviewed head `{head}` against base `{BASE}`.\n\n### What to fix\n\n| | Finding |\n|:-:|---|\n| ❌ | Fix it |\n"
        )
    }

    fn pull() -> Pull {
        Pull {
            number: 7,
            head: HEAD.to_owned(),
            mergeable: "MERGEABLE".to_owned(),
            merge_state_status: "BLOCKED".to_owned(),
            ..Pull::default()
        }
    }

    fn classified(pull: &Pull, failed: bool) -> Work {
        classify(pull, AUTHOR, &trust(), failed)
    }

    #[test]
    fn a_conflict_comes_before_a_failed_check_and_findings() {
        let mut pull = pull();
        let body = report("changes needed", HEAD);
        pull.notes
            .push(note("bot", "MEMBER", "2027-01-01T00:00:00Z", &body));
        assert_eq!(classified(&pull, true), Work::FailedCi);
        assert_eq!(classified(&pull, false), Work::Findings);
        pull.merge_state_status = "DIRTY".to_owned();
        assert_eq!(classified(&pull, true), Work::Conflict);
        pull.merge_state_status = "UNKNOWN".to_owned();
        pull.mergeable = "CONFLICTING".to_owned();
        assert_eq!(classified(&pull, false), Work::Conflict);
    }

    #[test]
    fn only_the_latest_trusted_report_of_the_head_counts() {
        let mut pull = pull();
        assert_eq!(classified(&pull, false), Work::Ok);
        let needed = report("changes needed", HEAD);
        pull.notes
            .push(note("bot", "MEMBER", "2027-01-01T00:00:00Z", &needed));
        let fine = report("no problems found", HEAD);
        pull.notes
            .push(note("bot", "MEMBER", "2027-01-01T01:00:00Z", &fine));
        assert_eq!(classified(&pull, false), Work::Ok);
        let older = report("changes needed", OLD);
        pull.notes
            .push(note("bot", "MEMBER", "2027-01-01T02:00:00Z", &older));
        assert_eq!(classified(&pull, false), Work::Ok);
        pull.notes.push(review(
            "person",
            "2027-01-01T03:00:00Z",
            "COMMENTED",
            &report("changes needed", HEAD),
        ));
        assert_eq!(classified(&pull, false), Work::Findings);
    }

    #[test]
    fn a_strangers_report_or_request_is_not_a_finding() {
        let mut pull = pull();
        let forged = report("changes needed", HEAD);
        pull.notes
            .push(note("stranger", "NONE", "2027-01-01T00:00:00Z", &forged));
        let mut request = review("stranger", "2027-01-01T00:00:00Z", "CHANGES_REQUESTED", "");
        request.author_association = "CONTRIBUTOR".to_owned();
        pull.notes.push(request);
        assert_eq!(classified(&pull, false), Work::Ok);
    }

    #[test]
    fn a_report_in_a_code_block_or_of_a_short_head_is_not_a_finding() {
        let mut pull = pull();
        let quoted = format!("```\n{}```", report("changes needed", HEAD));
        pull.notes
            .push(note("bot", "MEMBER", "2027-01-01T00:00:00Z", &quoted));
        let short = report("changes needed", HEAD).replace(HEAD, &HEAD[..7]);
        pull.notes
            .push(note("bot", "MEMBER", "2027-01-01T00:00:00Z", &short));
        assert_eq!(classified(&pull, false), Work::Ok);
    }

    #[test]
    fn an_answer_from_the_author_after_the_findings_settles_them() {
        let mut pull = pull();
        let body = report("changes needed", HEAD);
        pull.notes
            .push(note("bot", "MEMBER", "2027-01-01T00:00:00Z", &body));
        pull.notes
            .push(note("other", "MEMBER", "2027-01-01T01:00:00Z", "Me too."));
        assert_eq!(classified(&pull, false), Work::Findings);
        pull.notes.push(note(
            AUTHOR,
            "CONTRIBUTOR",
            "2027-01-01T02:00:00Z",
            "Asked a maintainer.",
        ));
        assert_eq!(classified(&pull, false), Work::Ok);
    }

    #[test]
    fn a_standing_request_for_changes_is_a_finding() {
        let mut pull = pull();
        pull.notes.push(review(
            "person",
            "2027-01-01T00:00:00Z",
            "CHANGES_REQUESTED",
            "No.",
        ));
        assert_eq!(classified(&pull, false), Work::Findings);
        pull.notes
            .push(review("Person", "2027-01-01T00:10:00Z", "APPROVED", ""));
        assert_eq!(classified(&pull, false), Work::Ok);
        pull.notes.push(review(
            "person",
            "2027-01-01T00:20:00Z",
            "CHANGES_REQUESTED",
            "Not yet.",
        ));
        assert_eq!(classified(&pull, false), Work::Findings);
        pull.notes.push(review(
            AUTHOR,
            "2027-01-01T00:30:00Z",
            "COMMENTED",
            "Fixed.",
        ));
        assert_eq!(classified(&pull, false), Work::Ok);
    }

    #[test]
    fn the_human_review_gates_request_is_not_a_finding() {
        let mut pull = pull();
        let gate = format!(
            "Human review required\n\n{}",
            report("ready for maintainer review", HEAD)
        );
        pull.notes.push(review(
            "maintainer",
            "2027-01-01T00:00:00Z",
            "CHANGES_REQUESTED",
            &gate,
        ));
        assert_eq!(classified(&pull, false), Work::Ok);
        let needed = format!(
            "Human review required\n\n{}",
            report("changes needed", HEAD)
        );
        pull.notes.push(review(
            "maintainer",
            "2027-01-01T00:10:00Z",
            "CHANGES_REQUESTED",
            &needed,
        ));
        assert_eq!(classified(&pull, false), Work::Findings);
    }

    #[test]
    fn only_a_commit_or_trusted_activity_restarts_the_quiet_time() {
        let mut pull = pull();
        let trust = trust();
        assert_eq!(last_activity(&pull, &trust), 0);
        pull.committed = clock::instant("2027-01-01T00:20:00Z").unwrap();
        pull.notes
            .push(note("a", "OWNER", "2027-01-01T00:10:00Z", ""));
        assert_eq!(last_activity(&pull, &trust), pull.committed);
        pull.notes
            .push(note("stranger", "NONE", "2027-01-01T00:50:00Z", ""));
        pull.notes
            .push(review("b", "2027-01-01T00:40:00Z", "PENDING", ""));
        assert_eq!(last_activity(&pull, &trust), pull.committed);
        pull.notes
            .push(review("b", "2027-01-01T00:30:00Z", "COMMENTED", ""));
        let latest = clock::instant("2027-01-01T00:30:00Z").unwrap();
        assert_eq!(last_activity(&pull, &trust), latest);
        assert_eq!(latest - pull.committed, QUIET / 2);
    }
}
