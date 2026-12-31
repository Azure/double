//! Finds the comments that ask the signed-in person a question.
use crate::{github::Comment, order::maintains};

/// The first line of each decision and answer, which GitHub doesn't show. Agents also post
/// reports from maintainers' accounts, so only this line says that a person decided.
pub(crate) const MARKER: &str = "<!-- human-review -->";

/// The team that authors tag to ask any maintainer for a decision.
const TEAM: &str = "Azure/double";

/// Whom a comment asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Person,
    /// Any maintainer. The first one who answers settles it.
    Team,
}

/// Whom `body` asks, if it tags `login` and has a question, or tags the maintainer team, which by
/// itself asks for a decision. Quoted lines and code blocks belong to someone else, and a note
/// that an agent posts on behalf of `login` doesn't tag them. Whether the question is still open
/// is for the agent to read.
pub(crate) fn asks(body: &str, login: &str) -> Option<Asked> {
    let (mut person, mut team, mut question) = (false, false, false);
    let mut code: Option<&str> = None;
    for line in body.lines().map(str::trim_start) {
        match (code, fence(line)) {
            (None, Some(open)) => code = Some(open),
            // A longer run of the same character closes a block too.
            (Some(open), Some(close))
                if close.starts_with(open) && close.len() == line.trim_end().len() =>
            {
                code = None;
            }
            (None, None) if !line.starts_with('>') => {
                person |= tagged(line, login);
                team |= tagged(line, TEAM);
                question |= questions(line);
            }
            _ => {}
        }
    }
    if person && question {
        Some(Asked::Person)
    } else if team {
        Some(Asked::Team)
    } else {
        None
    }
}

/// The run of backticks or tildes that opens or closes a code block on `line`. A line with
/// another backtick after the run holds inline code instead.
fn fence(line: &str) -> Option<&str> {
    let mark = line
        .chars()
        .next()
        .filter(|mark| matches!(mark, '`' | '~'))?;
    let rest = line.trim_start_matches(mark);
    let run = &line[..line.len() - rest.len()];
    (run.len() >= 3 && !(mark == '`' && rest.contains('`'))).then_some(run)
}

/// Whether `line` tags `name`, a login or a team, whose case doesn't matter.
fn tagged(line: &str, name: &str) -> bool {
    let line = line.to_ascii_lowercase();
    let tag = format!("@{}", name.to_ascii_lowercase());
    line.match_indices(&tag).any(|(at, _)| {
        let (before, after) = (&line[..at], &line[at + tag.len()..]);
        !before.ends_with(|last: char| last.is_alphanumeric() || last == '/')
            && !before.trim_end_matches('`').ends_with("behalf of ")
            && !after.starts_with(|next: char| next.is_alphanumeric() || matches!(next, '-' | '/'))
    })
}

/// Whether `line` has a question mark that ends a sentence, and not one inside a URL.
fn questions(line: &str) -> bool {
    line.match_indices('?').any(|(at, mark)| {
        !line[at + mark.len()..]
            .starts_with(|next: char| next.is_alphanumeric() || matches!(next, '=' | '&' | '%'))
    })
}

/// Whether one of `comments` answers the question at `url`, which asks `asked`: the person
/// themself, or for a question to the team, any maintainer.
pub(crate) fn answered(comments: &[Comment], login: &str, asked: Asked, url: &str) -> bool {
    let line = answer(url);
    comments.iter().any(|comment| {
        (comment.by(login) || (asked == Asked::Team && maintains(&comment.author_association)))
            && comment.body.starts_with(MARKER)
            && comment.body.lines().any(|other| other == line)
    })
}

/// The line that says which question a comment or review answers.
pub(crate) fn answer(url: &str) -> String {
    format!("Answers: {url}")
}

#[cfg(test)]
mod tests {
    use super::{Asked, asks};

    #[test]
    fn a_comment_asks_the_person_or_the_team() {
        let (person, team) = (Some(Asked::Person), Some(Asked::Team));
        for (body, expected) in [
            ("@person, should this split?", person),
            ("Should this split? cc @Person", person),
            ("**One question for `@person`:** keep it?", person),
            ("Two need you, @person:\n\n1. Is the rule right?", person),
            ("@azure/double Decisions needed: (1) the scope.", team),
            ("@Azure/double and @person, keep it?", person),
            ("@Azure/double-two, keep it?", None),
            ("@person, thanks. Fixed.", None),
            ("Should this split?", None),
            ("@person-two, should this split?", None),
            ("@person/team, should this split?", None),
            ("mail me@person?", None),
            (
                "Is it right?\n\nPosted by an AI on behalf of `@person`.",
                None,
            ),
            (
                "Is it right?\n\nPosted by an AI on behalf of @person.",
                None,
            ),
            ("> @person, should this split?\n\nYes.", None),
            ("```\n@person?\n```\nDone.", None),
            ("````\n```\n@person?\n````\nDone.", None),
            ("```sh\nx\n```\n@person, is it right?", person),
            ("```x``` is this right, @person?", person),
            ("@person, see https://example.com/a?b=c", None),
        ] {
            assert_eq!(asks(body, "person"), expected, "{body}");
        }
    }
}
