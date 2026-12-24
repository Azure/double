//! Looks for each piece of a run's evidence in a pull request description, and checks that each
//! action's commit is one the pull request, its stack, or another pull request of the run adds or
//! has landed, or was replaced by one that is.

use crate::git;
use factory_runner::evidence::{Action, Evidence, NO_ACTIONS};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag};

/// Something the description is missing, or a reason the run's evidence can't pass.
#[derive(Debug)]
pub(crate) struct Problem {
    /// What the problem is about: `heading`, `command`, `terminal`, `action`, or `commit`.
    pub(crate) kind: &'static str,
    /// Which one, such as `command 4`.
    pub(crate) subject: String,
    pub(crate) message: String,
}

/// The pull request's commits: those `head` contains and `base` doesn't. Each has the name the
/// check was given and the full commit ID it names.
#[derive(Debug)]
pub(crate) struct Range {
    pub(crate) base: (String, String),
    pub(crate) head: (String, String),
}

/// The stack the pull request is a layer of: the commits `head` contains and `trunk`, the branch
/// its bottom layer targets, doesn't. Named as in [`Range`].
#[derive(Debug)]
pub(crate) struct Stack {
    pub(crate) head: (String, String),
    pub(crate) trunk: (String, String),
}

/// Another pull request that delivers part of the same run, outside this one's stack. While it's
/// open, its commits are those `head` contains and the trunk, or the base without a stack,
/// doesn't. Once it has landed, `landed` holds its base and what the trunk has of it, and its
/// commits are those `head` contains and that base doesn't. Named as in [`Range`].
#[derive(Debug)]
pub(crate) struct Other {
    pub(crate) head: (String, String),
    pub(crate) landed: Option<Landed>,
}

/// What the trunk, or the base without a stack, has of the other pull request after it landed.
#[derive(Debug)]
pub(crate) struct Landed {
    /// The commit the other pull request's base pointed to when it landed, as given and resolved.
    pub(crate) base: (String, String),
    /// The last commit `base` shares with the other head, from which its changes are counted.
    pub(crate) fork_point: String,
    /// The patch IDs of the commits the trunk has and `fork_point` doesn't.
    pub(crate) patches: Vec<String>,
    /// Whether one of those is the whole other pull request in one commit, as a squash lands it.
    pub(crate) squashed: bool,
}

/// What the check found: what's missing, each action whose commit is in another layer of the
/// stack, and each whose commit is in the other pull request.
#[derive(Debug, Default)]
pub(crate) struct Findings {
    pub(crate) problems: Vec<Problem>,
    pub(crate) other_layers: Vec<Problem>,
    pub(crate) other_pull_request: Vec<Problem>,
    /// Commits outside the pull request and its stack that pass because later actions replaced
    /// them.
    pub(crate) replaced: Vec<Problem>,
}

/// Where an action's commit is.
#[derive(Debug)]
enum Place {
    PullRequest,
    /// In the stack and not in the pull request, with why.
    OtherLayer(String),
    /// In the other pull request and not in this one or its stack, with why.
    OtherPullRequest(String),
    /// Where the check can't accept it, with why.
    Outside(String),
}

/// What's missing from `body` for the run's `evidence`, in the order the summary shows it.
pub(crate) fn problems(
    evidence: &Evidence,
    body: &str,
    range: &Range,
    stack: Option<&Stack>,
    other: Option<&Other>,
) -> Result<Findings, String> {
    let mut problems = Vec::new();
    let mut problem = |kind, subject: &str, message| {
        problems.push(Problem {
            kind,
            subject: subject.to_owned(),
            message,
        });
    };
    let (run, version) = (&evidence.run, evidence.version);
    let heading = &evidence.heading;
    let section = section(body, heading).unwrap_or_else(|| {
        problem(
            "heading",
            "heading",
            format!(
                "the description has no heading for run `{run}` that reads:\n{heading}\nThe run's evidence goes under that heading, as `runner summary` prints it."
            ),
        );
        body
    });
    let commands = &evidence.commands;
    if commands.is_empty() {
        problem(
            "command",
            "commands",
            format!(
                "record version {version} keeps no runner commands, so it can't show how run `{run}` started and changed"
            ),
        );
    }
    for (number, message) in misplaced(section, commands, "command", "ran", run)
        .into_iter()
        .enumerate()
    {
        if let Some(message) = message {
            problem("command", &format!("command {}", number + 1), message);
        }
    }
    if let Some(step) = &evidence.running {
        problem(
            "terminal",
            "status",
            format!(
                "run `{run}` hasn't reached a terminal state: record version {version} says it's running at step `{step}`. Its evidence can pass once it completes or is blocked."
            ),
        );
    } else {
        let terminal = &evidence.terminal;
        if !shows(section, terminal) {
            let shown: Vec<&str> = section
                .lines()
                .filter(|line| line.starts_with("Terminal state:"))
                .collect();
            let instead = if shown.is_empty() {
                String::new()
            } else {
                format!("\nIt shows instead:\n{}", shown.join("\n"))
            };
            problem(
                "terminal",
                "terminal state",
                format!(
                    "the description doesn't state the terminal state of run `{run}` as recorded. Under the run's heading, it needs:\n{terminal}{instead}"
                ),
            );
        }
    }
    let mut findings = actions(evidence, section, range, stack, other)?;
    problems.append(&mut findings.problems);
    findings.problems = problems;
    Ok(findings)
}

/// What's missing from `section` for the run's actions, and where each action's commit is.
fn actions(
    evidence: &Evidence,
    section: &str,
    range: &Range,
    stack: Option<&Stack>,
    other: Option<&Other>,
) -> Result<Findings, String> {
    let mut findings = Findings::default();
    let run = &evidence.run;
    let items: Vec<String> = evidence
        .actions
        .iter()
        .map(|action| action.item.clone())
        .collect();
    if items.is_empty() && !shows(section, NO_ACTIONS) {
        findings.problems.push(Problem {
            kind: "action",
            subject: "actions".to_owned(),
            message: format!(
                "the description doesn't say that run `{run}` keeps no actions after it ended. Under the run's heading, it needs:\n{NO_ACTIONS}"
            ),
        });
    }
    let places = evidence
        .actions
        .iter()
        .map(|action| place(&action.commit, range, stack, other))
        .collect::<Result<Vec<_>, _>>()?;
    let passing = passing(&evidence.actions, &places);
    for (number, message) in misplaced(section, &items, "action", "was taken", run)
        .into_iter()
        .enumerate()
    {
        let subject = format!("action {}", number + 1);
        if let Some(message) = message {
            findings.problems.push(Problem {
                kind: "action",
                subject: subject.clone(),
                message,
            });
        }
        let commit = &evidence.actions[number].commit;
        let found = |message| Problem {
            kind: "commit",
            subject: subject.clone(),
            message: format!("the commit of {subject}, `{commit}`, {message}"),
        };
        match &places[number] {
            Place::OtherLayer(why) => findings
                .other_layers
                .push(found(format!("is in another layer of the stack: {why}"))),
            Place::OtherPullRequest(why) => findings
                .other_pull_request
                .push(found(format!("is in the other pull request: {why}"))),
            Place::Outside(why) if passing[number] => findings.replaced.push(found(format!(
                "{why}. Replaced by {}.",
                named(&evidence.actions[number].replacements)
            ))),
            Place::Outside(why) => findings.problems.push(found(why.clone())),
            Place::PullRequest => {}
        }
    }
    Ok(findings)
}

/// The actions at `indexes`, as a message names them: `action 2`, or `actions 2 and 3`.
fn named(indexes: &[usize]) -> String {
    let numbers: Vec<String> = indexes
        .iter()
        .map(|index| (index + 1).to_string())
        .collect();
    match numbers.as_slice() {
        [one] => format!("action {one}"),
        [rest @ .., last] => format!("actions {} and {last}", rest.join(", ")),
        [] => String::new(),
    }
}

/// Whether each action leads to a commit a reviewer can open: its own, or when later actions
/// replaced it, the commits of all of those.
fn passing(actions: &[Action], places: &[Place]) -> Vec<bool> {
    let mut passing = vec![false; actions.len()];
    for (number, action) in actions.iter().enumerate().rev() {
        let replacements = &action.replacements;
        passing[number] = !matches!(places[number], Place::Outside(_))
            || (!replacements.is_empty() && replacements.iter().all(|&later| passing[later]));
    }
    passing
}

/// For each of `items`, the run's `noun`s in the order they `happened`, why `section` doesn't
/// show it where it belongs, or `None` when it does.
fn misplaced(
    section: &str,
    items: &[String],
    noun: &str,
    happened: &str,
    run: &str,
) -> Vec<Option<String>> {
    placed(section, items)
        .into_iter()
        .zip(items)
        .enumerate()
        .map(|(index, (place, item))| {
            let number = index + 1;
            match place {
                Placed::InOrder => None,
                Placed::Before(ahead) => Some(format!(
                    "the description shows {noun} {number} of run `{run}` before {noun} {}, but it {happened} after. Under the run's heading, after {noun} {}, it needs:\n{item}",
                    ahead + 1,
                    ahead + 1
                )),
                Placed::Missing => Some(format!(
                    "the description doesn't show {noun} {number} of run `{run}` as recorded. Under the run's heading, it needs:\n{item}"
                )),
            }
        })
        .collect()
}

/// Where `commit` is, in the pull request's `range`, else in its `stack`, else in the `other`
/// pull request.
fn place(
    commit: &str,
    range: &Range,
    stack: Option<&Stack>,
    other: Option<&Other>,
) -> Result<Place, String> {
    let ((base, base_id), (head, head_id)) = (&range.base, &range.head);
    if !git::exists(commit)? {
        return Ok(Place::Outside(
            "isn't a commit in this repository".to_owned(),
        ));
    }
    let why = if !git::contains(head_id, commit)? {
        format!("head `{head}` doesn't contain it")
    } else if git::contains(base_id, commit)? {
        format!("base `{base}` already contains it")
    } else {
        return Ok(Place::PullRequest);
    };
    let (outside, (trunk, trunk_id)) = match stack {
        Some(Stack {
            head: (stack_head, stack_head_id),
            trunk,
        }) => {
            if git::contains(stack_head_id, commit)? && !git::contains(&trunk.1, commit)? {
                return Ok(Place::OtherLayer(why));
            }
            (
                format!(
                    "isn't in the pull request: {why}. It isn't in the rest of the stack either, between trunk `{}` and stack head `{stack_head}`",
                    trunk.0
                ),
                trunk,
            )
        }
        None => (format!("isn't in the pull request: {why}"), &range.base),
    };
    let Some(Other {
        head: (other, other_id),
        landed,
    }) = other
    else {
        return Ok(Place::Outside(outside));
    };
    let Some(landed) = landed else {
        return Ok(
            if git::contains(other_id, commit)? && !git::contains(trunk_id, commit)? {
                Place::OtherPullRequest(why)
            } else {
                Place::Outside(format!(
                    "{outside}. It isn't in the other pull request either, between `{trunk}` and its head `{other}`"
                ))
            },
        );
    };
    let other_base = &landed.base.0;
    if !git::contains(other_id, commit)? || git::contains(&landed.fork_point, commit)? {
        return Ok(Place::Outside(format!(
            "{outside}. It isn't in the other pull request either, between its base `{other_base}` and its head `{other}`"
        )));
    }
    let arrived = if git::contains(trunk_id, commit)? {
        Some("as this commit")
    } else if git::patch_ids(&[
        "show",
        "--no-color",
        "--no-ext-diff",
        "--pretty=medium",
        commit,
    ])?
    .iter()
    .any(|id| landed.patches.contains(id))
    {
        Some("as a commit with the same changes")
    } else if landed.squashed {
        Some("in one commit with all of the other pull request's changes")
    } else {
        None
    };
    Ok(match arrived {
        Some(how) => Place::OtherPullRequest(format!(
            "{why}. The other pull request landed it on `{trunk}` {how}"
        )),
        None => Place::Outside(format!(
            "{outside}. It's in the other pull request, between its base `{other_base}` and its head `{other}`, but `{trunk}` doesn't have it: not this commit, not one with the same changes, and not the whole other pull request in one commit"
        )),
    })
}

/// The part of `body` under the heading `heading`, or `None` when no heading is that line.
///
/// A Markdown parser finds the headings, so a line in a code block or an HTML block isn't one.
/// The section ends at the next heading of level 1 to 3, however it's written. It also ends at
/// any line that would be a level 1 to 3 heading whose title starts like `heading`'s, up to its
/// first backtick, even where that line isn't a heading, so another run's evidence never counts.
fn section<'a>(body: &'a str, heading: &str) -> Option<&'a str> {
    let headings = headings(body);
    let start = headings
        .iter()
        .find(|&&(at, _)| line(body, at) == heading)?
        .0;
    let after = start + heading.len();
    let end = headings
        .iter()
        .find(|&&(at, level)| at > after && level <= HeadingLevel::H3)
        .map_or(body.len(), |&(at, _)| at);
    let label = atx(heading).map_or(heading, |(_, title)| {
        title.split('`').next().unwrap_or(title)
    });
    let end = starts(&body[..end])
        .filter(|&at| at > after)
        .find(|&at| {
            atx(line(body, at)).is_some_and(|(level, title)| level <= 3 && title.starts_with(label))
        })
        .unwrap_or(end);
    Some(&body[after..end])
}

/// Each heading in `body`, in order: where its first line starts, and its level.
fn headings(body: &str) -> Vec<(usize, HeadingLevel)> {
    Parser::new_ext(body, Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES)
        .into_offset_iter()
        .filter_map(|(event, range)| match event {
            Event::Start(Tag::Heading { level, .. }) => Some((
                body[..range.start].rfind('\n').map_or(0, |at| at + 1),
                level,
            )),
            _ => None,
        })
        .collect()
}

/// Where a section shows one of a list of pieces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placed {
    /// After the piece ahead of it.
    InOrder,
    /// Only before piece `n` (counting from 0), the last one ahead of it that's in order.
    Before(usize),
    /// Nowhere.
    Missing,
}

/// Where `section` shows each of `items`, which go in order.
fn placed(section: &str, items: &[String]) -> Vec<Placed> {
    let mut last: Option<(usize, usize)> = None;
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let from = last.map_or(0, |(_, end)| end);
            match (find(section, item, from), last) {
                (Some(end), _) => {
                    last = Some((index, end));
                    Placed::InOrder
                }
                (None, Some((ahead, _))) if shows(section, item) => Placed::Before(ahead),
                _ => Placed::Missing,
            }
        })
        .collect()
}

/// Whether `text` holds `piece` as whole lines.
fn shows(text: &str, piece: &str) -> bool {
    find(text, piece, 0).is_some()
}

/// Where the first match of `piece` as whole lines of `text`, starting at or after `from`, ends.
fn find(text: &str, piece: &str, from: usize) -> Option<usize> {
    starts(text).filter(|&at| at >= from).find_map(|at| {
        text[at..]
            .strip_prefix(piece)
            .filter(|rest| rest.is_empty() || rest.starts_with('\n'))
            .map(|_| at + piece.len())
    })
}

/// Where each line of `text` starts.
fn starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1))
}

/// The line of `text` that starts at `at`, without its line ending.
fn line(text: &str, at: usize) -> &str {
    text[at..].split('\n').next().unwrap_or_default()
}

/// The level and title of a Markdown heading line written with `#` marks, after any indentation
/// or quote marks, or `None` for any other line.
fn atx(line: &str) -> Option<(usize, &str)> {
    let line = line.trim_start_matches([' ', '\t', '>']);
    let marks = line.len() - line.trim_start_matches('#').len();
    let rest = &line[marks..];
    ((1..=6).contains(&marks) && (rest.is_empty() || rest.starts_with([' ', '\t'])))
        .then(|| (marks, rest.trim()))
}

#[cfg(test)]
mod tests {
    use super::{Placed, find, placed, section, shows};

    /// A piece counts only where it starts and ends a line.
    #[test]
    fn pieces_match_whole_lines() {
        let text = "a\nTerminal state: completed.\nb";
        assert!(shows(text, "Terminal state: completed."));
        assert!(!shows(text, "state: completed."));
        assert!(!shows(text, "Terminal state: completed"));
        assert!(!shows(
            "x Terminal state: completed.",
            "Terminal state: completed."
        ));
    }

    /// A run's section ends at the next heading of its level or higher, not at a deeper one.
    #[test]
    fn sections_end_at_the_next_heading_of_their_level() {
        let body = "## Validation\n### Run `a`\none\n#### Detail\ntwo\n### Run `b`\nthree\n";
        assert_eq!(
            section(body, "### Run `a`"),
            Some("\none\n#### Detail\ntwo\n")
        );
        assert_eq!(section(body, "### Run `b`"), Some("\nthree\n"));
        assert_eq!(section(body, "### Run `c`"), None);
        assert_eq!(section("### Run `a`", "### Run `a`"), Some(""));
    }

    /// A section starts only at a real heading, not at the same line in a code or HTML block.
    #[test]
    fn sections_start_at_a_heading() {
        let run = "### Run `a`";
        assert_eq!(
            section("```\n### Run `a`\n```\n### Run `a`\none", run),
            Some("\none")
        );
        assert_eq!(
            section("<details>\n### Run `a`\none\n</details>", run),
            None
        );
    }

    /// Indented, quoted, and underlined headings end a section. A `#` line in a fenced code block
    /// doesn't, unless it's another run's heading.
    #[test]
    fn sections_end_at_headings_however_they_are_written() {
        let run = "### Run `a`";
        let cases = [
            ("### Run `a`\none\n   ## Next\ntwo", "\none\n"),
            ("### Run `a`\none\n> ## Quoted\ntwo", "\none\n"),
            ("### Run `a`\none\n\nNext\n---\ntwo", "\none\n\n"),
            ("### Run `a`\none\nNext\n===\ntwo", "\n"),
            ("### Run `a`\none\n\n---\ntwo", "\none\n\n---\ntwo"),
            (
                "### Run `a`\n```sh\n# comment\n```\none\n## Next",
                "\n```sh\n# comment\n```\none\n",
            ),
            (
                "### Run `a`\n~~~\n## Not a heading\n~~~\none",
                "\n~~~\n## Not a heading\n~~~\none",
            ),
            (
                "### Run `a`\none\n```\n### Run `b`\ntwo\n```",
                "\none\n```\n",
            ),
            ("### Run `a`\n``` `x` ```\n## Next", "\n``` `x` ```\n"),
            (
                "### Run `a`\n- Printed with:\n  ```sh\n  # comment\n## Next\ntwo",
                "\n- Printed with:\n  ```sh\n  # comment\n",
            ),
            (
                "### Run `a`\n ```sh\n run\n```\n## Next\ntwo",
                "\n ```sh\n run\n```\n",
            ),
            (
                "### Run `a`\n  ```sh\nrun\n```\n## Next\ntwo",
                "\n  ```sh\nrun\n```\n",
            ),
            (
                "### Run `a`\n- Printed with:\n   ```sh\n   run\n  ```\n  ## Next\ntwo",
                "\n- Printed with:\n   ```sh\n   run\n  ```\n",
            ),
            (
                "### Run `a`\n- Printed with:\n  ```sh\n  run\n```\ntext\n```\n\n## Next\ntwo",
                "\n- Printed with:\n  ```sh\n  run\n```\ntext\n```\n\n",
            ),
            (
                "### Run `a`\n- ```sh\n  run\n  ```\n\n  ## Next\n\ntwo",
                "\n- ```sh\n  run\n  ```\n\n",
            ),
            (
                "### Run `a`\n<div>\n```\n</div>\n\n## Next\ntwo",
                "\n<div>\n```\n</div>\n\n",
            ),
        ];
        let wrong: Vec<_> = cases
            .iter()
            .filter(|&&(body, expected)| section(body, run) != Some(expected))
            .map(|&(body, _)| (body, section(body, run)))
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Each piece is found after the one ahead of it.
    #[test]
    fn pieces_are_found_in_order() {
        let text = "b\na\nb\n";
        assert_eq!(find(text, "b", 0), Some(1));
        assert_eq!(find(text, "a", 1), Some(3));
        assert_eq!(find(text, "b", 3), Some(5));
        assert_eq!(find(text, "a", 3), None);
        let items = ["one".to_owned(), "three".to_owned(), "two".to_owned()];
        assert_eq!(
            placed("one\ntwo\nthree\n", &items),
            [Placed::InOrder, Placed::InOrder, Placed::Before(1)]
        );
        assert_eq!(
            placed("two\n", &items),
            [Placed::Missing, Placed::Missing, Placed::InOrder]
        );
    }
}
