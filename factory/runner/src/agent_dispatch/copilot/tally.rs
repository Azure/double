//! The AI credits a Copilot session has used so far, read from Copilot's record of the session
//! as it grows, so a call stopped before Copilot writes its usage report still says what it
//! spent.
//!
//! Copilot records each model call as a `session.usage_record` event, with its AI credits in
//! billionths at `data.usage.copilotUsage.totalNanoAiu`, and each compaction of the
//! conversation as a `session.compaction_complete` event, with its AI credits at
//! `data.compactionTokensUsed.copilotUsage.totalNanoAiu`. Their sum is the `totalNanoAiu` that
//! Copilot 1.0.129 writes to its usage report when the session ends.
use serde_json::Value;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::PathBuf,
};

/// Copilot's record of one session, read so far.
pub(super) struct Tally {
    record: PathBuf,
    /// Whether the session's directory was seen to exist.
    seen: bool,
    /// How many bytes of the record have been read.
    read: u64,
    /// The start of a line Copilot hasn't finished writing.
    partial: Vec<u8>,
    /// The AI credits, in billionths, of the whole lines read.
    nano: u64,
}

impl Tally {
    /// A tally of the record at `record`, which Copilot may not have written yet.
    pub(super) const fn new(record: PathBuf) -> Self {
        Self {
            record,
            seen: false,
            read: 0,
            partial: Vec::new(),
            nano: 0,
        }
    }

    /// The directory Copilot keeps the session in, which exists once the session starts.
    pub(super) fn session(&self) -> Option<&std::path::Path> {
        self.record.parent()
    }

    /// Whether the session's directory never existed: it wasn't there when read, and no read
    /// found it. Copilot creates it when a session starts, so this shows no session started.
    pub(super) fn unstarted(&self) -> bool {
        !self.seen && self.gone()
    }

    fn gone(&self) -> bool {
        self.record
            .parent()
            .is_some_and(|session| matches!(session.try_exists(), Ok(false)))
    }

    /// The AI credits, in billionths, of every whole line in the record now. A line counts once
    /// Copilot ends it, and a line that isn't a JSON event counts nothing. `None` once the
    /// record is shorter than what was read, or gone after it was read: something rewrote it,
    /// so what was read no longer says what the session spent.
    pub(super) fn nano(&mut self) -> Option<u64> {
        self.seen |= !self.gone();
        let mut added = Vec::new();
        let read = File::open(&self.record).and_then(|mut file| {
            if file.metadata()?.len() < self.read {
                return Err(io::ErrorKind::NotFound.into());
            }
            file.seek(SeekFrom::Start(self.read))?;
            file.read_to_end(&mut added)
        });
        match read {
            Err(error) if error.kind() == io::ErrorKind::NotFound && self.read > 0 => return None,
            Err(_) => return Some(self.nano),
            Ok(_) => {}
        }
        self.read += added.len() as u64;
        self.partial.extend(added);
        while let Some(end) = self.partial.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=end).collect();
            self.nano = self.nano.saturating_add(charged(&line));
        }
        Some(self.nano)
    }
}
/// The AI credits, in billionths, one event of the record charges.
fn charged(line: &[u8]) -> u64 {
    let Ok(event) = serde_json::from_slice::<Value>(line) else {
        return 0;
    };
    let usage = match event["type"].as_str() {
        Some("session.usage_record") => &event["data"]["usage"],
        Some("session.compaction_complete") => &event["data"]["compactionTokensUsed"],
        _ => return 0,
    };
    usage["copilotUsage"]["totalNanoAiu"].as_u64().unwrap_or(0)
}
