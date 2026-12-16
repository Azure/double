//! Copilot's report, in its process logs, that it dropped events from a session's stream. The
//! reply Copilot prints comes from that stream, so after a drop the reply can be missing parts
//! and still parse.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Where the warning comes from: Copilot's router, which passes a session's events to the part
/// that prints the reply. Other parts of Copilot, such as its analytics, drop events of their
/// own that carry none of the reply.
const ROUTER: &str = "[rust:copilot_sdk::router]";

/// The reason this program gives when Copilot dropped events from the reply's stream.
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

    /// The `reply-incomplete` reason when the lines logged since [`Logs::before`] say Copilot
    /// dropped events from the reply's stream: how many it dropped and which logs say so.
    /// Copilot 1.0.125 writes each drop as a router warning that says `dropped events` and
    /// counts them as `"dropped":N`.
    pub(super) fn dropped(&self) -> Option<String> {
        let mut events = 0;
        let mut named = Vec::new();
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
                named.push(format!("`{}`", file.display()));
            }
        }
        if named.is_empty() {
            return None;
        }
        let events = if events == 0 {
            "events".to_owned()
        } else {
            format!("{events} events")
        };
        Some(format!(
            "{INCOMPLETE}: Copilot dropped {events} from the stream it prints the reply from, \
             as {} says, so the reply can be missing parts and the step has no output",
            named.join(" and ")
        ))
    }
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
