//! Copilot's report, in its process logs, that it dropped events from a session's stream, and
//! Copilot's own record of that session. After a drop, the printed reply can be missing parts
//! and still parse, so the session's record either shows the printed reply whole or holds the
//! whole reply in its place.
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

/// Where the warning comes from: Copilot's router, which passes a session's events to the part
/// that prints the reply. Other parts of Copilot, such as its analytics, drop events of their
/// own that carry none of the reply.
const ROUTER: &str = "[rust:copilot_sdk::router]";

/// The reason this program gives when Copilot dropped events from the reply's stream and its
/// record of the session doesn't hold the reply whole.
const INCOMPLETE: &str = "reply-incomplete";

/// How long each log in a folder was before a call, so the call's own lines can be told from
/// those of an earlier call that logged to the same folder.
pub(super) struct Logs {
    dir: PathBuf,
    lengths: BTreeMap<PathBuf, u64>,
}

impl Logs {
    /// Notes how long each log in `dir` is now.
    pub(super) fn before(dir: &Path) -> Self {
        let lengths = files(dir)
            .into_iter()
            .filter_map(|file| Some((file.clone(), fs::metadata(&file).ok()?.len())))
            .collect();
        Self {
            dir: dir.to_path_buf(),
            lengths,
        }
    }

    /// What the lines logged since [`Logs::before`] mean for `reply`, the reply Copilot printed.
    /// When they say Copilot dropped events from a session's stream, Copilot's record of that
    /// session, under `home`, decides: a record whose last assistant message `reply` ends with
    /// leaves `reply` as it is, and a record that holds that message whole while `reply` lost
    /// part of it gives the message in its place, with a note that says where it came from. The
    /// error is the `reply-incomplete` reason when no record shows the reply whole: how many
    /// events Copilot dropped, which logs say so, and what the record lacks. Copilot 1.0.125
    /// writes each drop as a router warning that says `dropped events`, names the session as
    /// `"session_id":"ID"`, and counts the events as `"dropped":N`.
    pub(super) fn reply(
        &self,
        reply: &str,
        home: Option<&Path>,
    ) -> Result<Option<Recorded>, String> {
        let mut events = 0;
        let mut named = Vec::new();
        let mut sessions = BTreeSet::new();
        for file in files(&self.dir) {
            let Ok(bytes) = fs::read(&file) else {
                continue;
            };
            // A log shorter than before was written anew, so all of it is the call's.
            let from = self
                .lengths
                .get(&file)
                .and_then(|&from| usize::try_from(from).ok())
                .filter(|&from| from <= bytes.len())
                .unwrap_or(0);
            let text = String::from_utf8_lossy(&bytes[from..]);
            let drops: Vec<&str> = text
                .lines()
                .filter(|line| line.contains(ROUTER) && line.contains("dropped events"))
                .collect();
            if !drops.is_empty() {
                events += drops.iter().map(|line| count(line)).sum::<u64>();
                sessions.extend(drops.iter().map(|line| session(line)));
                named.push(format!("`{}`", file.display()));
            }
        }
        if named.is_empty() {
            return Ok(None);
        }
        let events = if events == 0 {
            "events".to_owned()
        } else {
            format!("{events} events")
        };
        let dropped = format!(
            "Copilot dropped {events} from the stream it prints the reply from, as {} says",
            named.join(" and ")
        );
        let incomplete = |why: String| {
            format!(
                "{INCOMPLETE}: {dropped}, and {why}, so the reply can be missing parts and the \
                 step has no output"
            )
        };
        let mut records = Vec::new();
        for session in &sessions {
            let record = match (session, home) {
                (None, _) => Err(
                    "the warning names no session whose name holds only letters, \
                                  digits, and hyphens"
                        .to_owned(),
                ),
                (Some(_), None) => {
                    Err("neither `COPILOT_HOME` nor a home directory locates its record".to_owned())
                }
                (Some(id), Some(home)) => last(home, id),
            };
            records.push(record.map_err(incomplete)?);
        }
        let printed = reply.trim_end();
        let short = records
            .iter()
            .find(|(message, _)| !printed.ends_with(message.as_str()));
        match (short, records.as_slice()) {
            (None, _) => Ok(None),
            // The record of the reply's own session holds the reply whole, so it stands in for
            // the printed reply that lost part of it.
            (Some(_), [(message, path)]) => Ok(Some(Recorded {
                reply: format!("{message}\n"),
                note: format!(
                    "{dropped}, so the reply is the last assistant message in its record of the \
                     session, `{}`",
                    path.display()
                ),
            })),
            (Some((_, path)), _) => Err(incomplete(format!(
                "the printed reply doesn't end with the last assistant message in `{}`",
                path.display()
            ))),
        }
    }
}

/// The reply Copilot's record of the session holds, in place of the printed reply that lost part
/// of it, and the note that says why.
pub(super) struct Recorded {
    pub(super) reply: String,
    pub(super) note: String,
}

/// The last assistant message in Copilot's record of session `id` under `home`,
/// `session-state/ID/events.jsonl`, with the record's path, when the record shows the session
/// finished: every line is a JSON event, the session shut down, and the session's last assistant
/// message has text. The error says what the record lacks.
fn last(home: &Path, id: &str) -> Result<(String, PathBuf), String> {
    let path = home.join("session-state").join(id).join("events.jsonl");
    let shown = path.display();
    let text = fs::read_to_string(&path).map_err(|error| {
        format!("Copilot's record of the session, `{shown}`, can't be read: {error}")
    })?;
    let mut shutdown = false;
    let mut last = None;
    // Every line is an event, so a blank line inside the record fails to parse. `lines` doesn't
    // yield the empty piece after the final newline.
    for (at, line) in text.lines().enumerate() {
        let event: Value = serde_json::from_str(line)
            .map_err(|error| format!("line {} of `{shown}` isn't JSON: {error}", at + 1))?;
        match event["type"].as_str() {
            Some("session.shutdown") => shutdown = true,
            // The last assistant message is the one to match, even when it has no text.
            Some("assistant.message") => {
                last = Some(
                    event["data"]["content"]
                        .as_str()
                        .filter(|content| !content.trim().is_empty())
                        .map(|content| content.trim_end().to_owned()),
                );
            }
            _ => {}
        }
    }
    if !shutdown {
        return Err(format!("`{shown}` has no `session.shutdown` event"));
    }
    let last = last
        .ok_or_else(|| format!("`{shown}` has no assistant message"))?
        .ok_or_else(|| format!("`{shown}` ends with an assistant message that has no text"))?;
    Ok((last, path))
}

/// The files in `dir`, sorted, or none when it can't be read.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    files
}

/// The number after `"dropped":` in a warning, or 0 when it has none.
fn count(line: &str) -> u64 {
    line.split_once("\"dropped\":").map_or(0, |(_, after)| {
        let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        after[..digits].parse().unwrap_or(0)
    })
}

/// The session a warning names after `"session_id":"`, or none when it names none or the name
/// holds anything but letters, digits, and hyphens, which couldn't name a session's folder.
fn session(line: &str) -> Option<String> {
    let (_, after) = line.split_once("\"session_id\":\"")?;
    let (id, _) = after.split_once('"')?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .then(|| id.to_owned())
}
