//! The agent runs the fixer started on each open pull request, kept in the state folder as
//! `attempts/NUMBER.json`, so it doesn't start the same run again or loop on one pull request.
//!
//! The fixer keeps only the runs since the latest activity of a person: a commit, comment, or
//! review that no agent run made. It removes the file of a pull request that is no longer open.
use crate::claim::Trust;
use crate::classify::{self, Pull, Work};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// One agent run: the head and work it was started for, and when it started and ended, in
/// seconds since the Unix epoch. Until it ends, `end` is when its time limit ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Attempt {
    pub(crate) head: String,
    pub(crate) work: String,
    pub(crate) start: u64,
    pub(crate) end: u64,
}

fn folder(state: &Path) -> PathBuf {
    state.join("attempts")
}

fn file(state: &Path, number: u64) -> PathBuf {
    folder(state).join(format!("{number}.json"))
}

/// The runs recorded for pull request `number`, or none.
pub(crate) fn read(state: &Path, number: u64) -> Result<Vec<Attempt>, String> {
    let path = file(state, number);
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|error| format!("cannot read {}: {error}", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

/// Records `attempts` for pull request `number`, or removes its file when there are none.
pub(crate) fn write(state: &Path, number: u64, attempts: &[Attempt]) -> Result<(), String> {
    let path = file(state, number);
    let result = if attempts.is_empty() {
        match fs::remove_file(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    } else {
        let text = serde_json::to_string_pretty(attempts).map_err(|error| error.to_string())?;
        fs::create_dir_all(folder(state)).and_then(|()| fs::write(&path, text))
    };
    result.map_err(|error| format!("cannot write {}: {error}", path.display()))
}

/// Removes the records of the pull requests that aren't in `open`.
pub(crate) fn prune(state: &Path, open: &[u64]) -> Result<(), String> {
    let entries = match fs::read_dir(folder(state)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("cannot read {}: {error}", state.display())),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let number = path
            .file_stem()
            .and_then(|stem| stem.to_str()?.parse().ok());
        if number.is_some_and(|number| !open.contains(&number)) {
            fs::remove_file(&path)
                .map_err(|error| format!("cannot remove {}: {error}", path.display()))?;
        }
    }
    Ok(())
}

/// The time of the latest commit, comment, or review on the pull request of `login` that no
/// agent run made: a comment or review by someone else whom `trust` trusts, or a commit or
/// note of `login` outside every run.
pub(crate) fn human(pull: &Pull, login: &str, trust: &Trust, attempts: &[Attempt]) -> u64 {
    let during = |time: u64| {
        attempts
            .iter()
            .any(|run| (run.start..=run.end).contains(&time))
    };
    pull.trusted(trust)
        .filter(|note| !classify::by(note, login) || !during(classify::at(note)))
        .map(classify::at)
        .chain((!during(pull.committed)).then_some(pull.committed))
        .max()
        .unwrap_or(0)
}

/// Keeps the runs that started after the latest activity of a person.
pub(crate) fn since(attempts: Vec<Attempt>, human: u64) -> Vec<Attempt> {
    attempts
        .into_iter()
        .filter(|run| run.start > human)
        .collect()
}

/// Whether a run was started for `work` at `head`.
pub(crate) fn tried(attempts: &[Attempt], head: &str, work: Work) -> bool {
    attempts
        .iter()
        .any(|run| run.head == head && run.work == work.name())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claim::{Comment, User};

    const LOGIN: &str = "me";

    fn note(login: &str, association: &str, at: &str) -> Comment {
        Comment {
            id: 1,
            body: String::new(),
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

    fn run(head: &str, start: u64, end: u64) -> Attempt {
        Attempt {
            head: head.to_owned(),
            work: "failed-ci".to_owned(),
            start,
            end,
        }
    }

    fn trust() -> Trust {
        Trust {
            logins: vec![LOGIN.to_owned()],
        }
    }

    #[test]
    fn what_an_agent_run_did_is_not_a_persons_activity() {
        // 2027-01-15T07:00:00Z is 1_799_996_400.
        let runs = [run("a", 1_799_996_000, 1_799_997_000)];
        let pull = Pull {
            committed: 1_799_996_500,
            notes: vec![note(LOGIN, "NONE", "2027-01-15T07:00:00Z")],
            ..Pull::default()
        };
        assert_eq!(human(&pull, LOGIN, &trust(), &runs), 0);
        let pull = Pull {
            committed: 1_800_000_000,
            ..pull
        };
        assert_eq!(human(&pull, LOGIN, &trust(), &runs), 1_800_000_000);
    }

    #[test]
    fn a_maintainer_or_a_stranger_is_judged_by_trust_not_by_the_run() {
        let runs = [run("a", 1_799_996_000, 1_799_997_000)];
        let mut pull = Pull {
            committed: 1,
            notes: vec![note("maintainer", "MEMBER", "2027-01-15T07:00:00Z")],
            ..Pull::default()
        };
        assert_eq!(human(&pull, LOGIN, &trust(), &runs), 1_799_996_400);
        pull.notes = vec![note("stranger", "NONE", "2027-01-15T07:00:00Z")];
        assert_eq!(human(&pull, LOGIN, &trust(), &runs), 1);
    }

    #[test]
    fn only_runs_since_a_persons_activity_count() {
        let runs = vec![run("a", 10, 20), run("b", 30, 40)];
        assert_eq!(since(runs.clone(), 25), [run("b", 30, 40)]);
        assert!(tried(&runs, "a", Work::FailedCi));
        assert!(!tried(&runs, "a", Work::Findings));
        assert!(!tried(&runs, "c", Work::FailedCi));
    }
}
