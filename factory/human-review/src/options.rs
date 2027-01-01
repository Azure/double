//! The command line of `human-review`.
use crate::github::Revision;
use std::path::PathBuf;

pub(crate) const USAGE: &str = "usage: human-review wait [--state DIR] [--once] [--interval SECONDS]
       human-review post NUMBER --head SHA --base BRANCH --merge-base SHA --decision approve|request-changes --body FILE [--state DIR] [--answers COMMENT]... [--dismiss REVIEW]...
       human-review answer NUMBER --head SHA --base BRANCH --merge-base SHA --answers COMMENT... --body FILE [--state DIR]
       human-review skip NUMBER --head SHA --base BRANCH --merge-base SHA [--state DIR] [--for-good]
       human-review skip NUMBER --comment COMMENT [--state DIR] [--for-good]";

/// The shortest `--interval`, so waiting doesn't call GitHub in a tight loop.
const SHORTEST: u64 = 30;

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) command: Command,
    pub(crate) state: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Wait { once: bool, interval: u64 },
    Post(Post),
    Answer(Answer),
    Skip { item: Item, for_good: bool },
}

/// What to leave out of the list.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Comment(String),
    Revision { number: u64, read: Revision },
}

/// A decision to post.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Post {
    pub(crate) number: u64,
    /// What the person read before they decided.
    pub(crate) read: Revision,
    pub(crate) decision: Decision,
    pub(crate) body: PathBuf,
    /// The comments whose questions the decision answers.
    pub(crate) answers: Vec<String>,
    /// The IDs of the reviews that the decision answers.
    pub(crate) dismiss: Vec<u64>,
}

/// An answer to questions, to post as a comment.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) number: u64,
    /// What the person read before they answered.
    pub(crate) read: Revision,
    pub(crate) answers: Vec<String>,
    pub(crate) body: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Approve,
    RequestChanges,
}

/// Parses the arguments after the program's name. Without `--state`, the state folder is `default`.
pub(crate) fn parse(args: &[String], default: Option<PathBuf>) -> Result<Options, String> {
    let mut args = args.iter();
    let name = args.next().map_or("", String::as_str);
    let number = match name {
        "post" | "answer" | "skip" => {
            let number = args
                .next()
                .ok_or_else(|| format!("`{name}` needs a pull request number"))?;
            whole(number, "a pull request number")?
        }
        "wait" => 0,
        _ => return Err("the command is `wait`, `post`, `answer`, or `skip`".to_owned()),
    };
    let (mut once, mut interval, mut for_good) = (false, 300, false);
    let (mut dismiss, mut answers) = (Vec::new(), Vec::new());
    let (mut state, mut head, mut decision, mut body) = (None, None, None, None);
    let (mut base, mut merge_base, mut skipped) = (None, None, None);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("`{arg}` needs a value"));
        match (name, arg.as_str()) {
            (_, "--state") => state = Some(PathBuf::from(value()?)),
            ("wait", "--once") => once = true,
            ("wait", "--interval") => {
                interval = whole(value()?, "a number of seconds")?;
                if interval < SHORTEST {
                    return Err(format!("`--interval` is at least {SHORTEST} seconds"));
                }
            }
            ("post" | "answer" | "skip", "--head") => head = Some(commit(value()?)?),
            ("skip", "--comment") => skipped = Some(comment(value()?)?),
            ("skip", "--for-good") => for_good = true,
            ("post" | "answer" | "skip", "--base") => base = Some(value()?.clone()),
            ("post" | "answer" | "skip", "--merge-base") => merge_base = Some(commit(value()?)?),
            ("post" | "answer", "--answers") => answers.push(comment(value()?)?),
            ("post", "--decision") => {
                decision = Some(match value()?.as_str() {
                    "approve" => Decision::Approve,
                    "request-changes" => Decision::RequestChanges,
                    other => {
                        return Err(format!(
                            "`--decision` is `approve` or `request-changes`, not `{other}`"
                        ));
                    }
                });
            }
            ("post" | "answer", "--body") => body = Some(PathBuf::from(value()?)),
            ("post", "--dismiss") => dismiss.push(whole(value()?, "a review ID")?),
            _ => return Err(format!("`{arg}` isn't an option of `{name}`")),
        }
    }
    let state = state.or(default).ok_or(
        "`--state DIR` is missing, and no cache folder is set in the environment, so add `--state DIR`",
    )?;
    let command = match name {
        "wait" => Command::Wait { once, interval },
        "skip" => Command::Skip {
            item: match skipped {
                Some(_) if head.is_some() || base.is_some() || merge_base.is_some() => {
                    return Err("`skip` takes a comment or a revision, not both".to_owned());
                }
                Some(comment) => Item::Comment(comment),
                None => Item::Revision {
                    number,
                    read: revision(head, base, merge_base)?,
                },
            },
            for_good,
        },
        "answer" if answers.is_empty() => {
            return Err("`--answers COMMENT` is missing".to_owned());
        }
        "answer" => Command::Answer(Answer {
            number,
            read: revision(head, base, merge_base)?,
            answers,
            body: body.ok_or("`--body FILE` is missing")?,
        }),
        _ => Command::Post(Post {
            number,
            read: revision(head, base, merge_base)?,
            decision: decision.ok_or("`--decision` is missing")?,
            body: body.ok_or("`--body FILE` is missing")?,
            answers,
            dismiss,
        }),
    };
    Ok(Options { command, state })
}

/// What the person read, which takes all three options.
fn revision(
    head: Option<String>,
    base: Option<String>,
    merge_base: Option<String>,
) -> Result<Revision, String> {
    Ok(Revision {
        head: head.ok_or("`--head SHA` is missing")?,
        base: base.ok_or("`--base BRANCH` is missing")?,
        merge_base: merge_base.ok_or("`--merge-base SHA` is missing")?,
    })
}

fn whole(value: &str, what: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|error| format!("`{value}` isn't {what}: {error}"))
}

/// A full commit ID, as GitHub writes one. It's also part of a file name in the state folder.
fn commit(value: &str) -> Result<String, String> {
    if value.len() == 40
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        Ok(value.to_owned())
    } else {
        Err(format!(
            "`{value}` isn't a full commit ID of 40 lowercase hexadecimal digits"
        ))
    }
}

/// The end of a comment's address, such as `issuecomment-1`. It's also a file name in the state
/// folder.
fn comment(value: &str) -> Result<String, String> {
    let number = ["issuecomment-", "pullrequestreview-", "discussion_r"]
        .iter()
        .find_map(|kind| value.strip_prefix(kind));
    match number {
        Some(number) if !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) => {
            Ok(value.to_owned())
        }
        _ => Err(format!(
            "`{value}` isn't the end of a comment's address, such as `issuecomment-1`"
        )),
    }
}
