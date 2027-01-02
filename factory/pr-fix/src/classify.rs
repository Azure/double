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

/// An open pull request, with its latest commit, comments, and reviews.
#[derive(Debug, Default)]
pub(crate) struct Pull {
    pub(crate) number: u64,
    pub(crate) is_draft: bool,
    pub(crate) head: String,
    pub(crate) mergeable: String,
    pub(crate) merge_state_status: String,
    pub(crate) review_decision: Option<String>,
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
/// reviewer's request for changes stands, and `author` hasn't commented or reviewed since.
fn findings(pull: &Pull, author: &str, trust: &Trust) -> bool {
    let reported = pull
        .trusted(trust)
        .filter_map(|note| Some((note, note.reported()?)))
        .filter(|(_, (head, _, _))| *head == pull.head)
        .max_by_key(|(note, _)| at(note))
        .filter(|(_, (_, _, result))| result.starts_with(CHANGES))
        .map(|(note, _)| at(note));
    let requested = (pull.review_decision.as_deref() == Some("CHANGES_REQUESTED"))
        .then(|| {
            pull.trusted(trust)
                .filter(|note| {
                    note.state.as_deref() == Some("CHANGES_REQUESTED") && !by(note, author)
                })
                .map(at)
                .max()
        })
        .flatten();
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

/// How many times the fixer reruns a workflow run whose jobs failed on infrastructure, after
/// which a person looks.
pub(crate) const RERUNS: u32 = 2;

/// Lines of a failed job's log that show a failure of the network or the runner, not the change.
/// A line with both parts of a pair matches.
const INFRASTRUCTURE: [(&str, &str); 7] = [
    ("Status code: 429", ""),
    ("All mirrors were tried", ""),
    ("Usable URL not found", ""),
    ("Failed to download metadata", ""),
    ("Cannot download Packages", ""),
    ("failed to write", "os error 2"),
    ("could not write", "os error 2"),
];

/// Whether every job in the log of a run's failed jobs, as `gh run view --log-failed` gives it,
/// failed on the network or the runner. Each line starts with the job's name and a tab.
pub(crate) fn infrastructure(log: &str) -> bool {
    let mut jobs: BTreeMap<&str, bool> = BTreeMap::new();
    for line in log.lines() {
        let Some((job, _)) = line.split_once('\t') else {
            continue;
        };
        let matched = INFRASTRUCTURE
            .iter()
            .any(|(first, second)| line.contains(first) && line.contains(second));
        *jobs.entry(job).or_default() |= matched;
    }
    !jobs.is_empty() && jobs.values().all(|matched| *matched)
}

/// The workflow run in the link of a check, such as
/// `https://github.com/Azure/double/actions/runs/12/job/34`, or `None` for a check that no
/// workflow run reports.
pub(crate) fn run_id(link: &str) -> Option<u64> {
    let (_, rest) = link.split_once("/actions/runs/")?;
    rest.split('/').next()?.parse().ok()
}

/// What to do about a workflow run that failed on infrastructure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rerun {
    /// Rerun its failed jobs.
    Start,
    /// Wait until it ends.
    Wait,
    /// It ran `RERUNS` more times, so a person looks.
    Exhausted,
}

/// What to do about a run whose status and attempt GitHub gives.
pub(crate) fn rerun(status: &str, attempt: u32) -> Rerun {
    if status != "completed" {
        Rerun::Wait
    } else if attempt > RERUNS {
        Rerun::Exhausted
    } else {
        Rerun::Start
    }
}

#[cfg(test)]
mod tests {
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

    fn note(login: &str, association: &str, at: &str, body: &str) -> Comment {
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
        pull.review_decision = Some("CHANGES_REQUESTED".to_owned());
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
        assert_eq!(classified(&pull, false), Work::Ok);
        pull.review_decision = Some("CHANGES_REQUESTED".to_owned());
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

    #[test]
    fn network_and_runner_failures_are_recognized() {
        for line in [
            "Status code: 429",
            "E: All mirrors were tried",
            "Usable URL not found",
            "Error: Failed to download metadata for repo",
            "E: Cannot download Packages",
            "error: failed to write file (os error 2)",
            "fatal: could not write index: os error 2",
        ] {
            assert!(infrastructure(&format!("Lint\tstep\t{line}\n")), "{line}");
        }
        for log in [
            "",
            "no tab Status code: 429\n",
            "Test\tstep\ttest thing ... FAILED\n",
            "Test\tstep\tfailed to write file: permission denied\n",
            "Lint\tstep\tStatus code: 429\nTest\tstep\ttest thing ... FAILED\n",
        ] {
            assert!(!infrastructure(log), "{log}");
        }
        let both =
            "Lint\tstep\tretrying\nLint\tstep\tStatus code: 429\nTest\tx\tUsable URL not found\n";
        assert!(infrastructure(both));
    }

    #[test]
    fn a_run_id_comes_from_a_workflow_runs_link() {
        let link = "https://github.com/Azure/double/actions/runs/12/job/34";
        assert_eq!(run_id(link), Some(12));
        assert_eq!(
            run_id("https://github.com/Azure/double/actions/runs/12"),
            Some(12)
        );
        assert_eq!(run_id("https://example.com/status/12"), None);
        assert_eq!(run_id(""), None);
    }

    #[test]
    fn a_run_is_rerun_twice_once_it_ends() {
        assert_eq!(rerun("in_progress", 1), Rerun::Wait);
        assert_eq!(rerun("queued", 3), Rerun::Wait);
        assert_eq!(rerun("completed", 1), Rerun::Start);
        assert_eq!(rerun("completed", RERUNS), Rerun::Start);
        assert_eq!(rerun("completed", RERUNS + 1), Rerun::Exhausted);
    }
}
