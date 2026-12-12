//! The programs a run starts itself: command steps, validators, and interruption checks.
use super::Run;
use std::{
    collections::BTreeMap,
    io::Write,
    process::{Command, Stdio},
};

/// The longest command or validator output kept in a repair task, in bytes.
const DETAIL: usize = 4096;

impl Run {
    /// Runs an interruption check. `Some(true)` with its output means the interrupted action
    /// took effect, `Some(false)` that it did not, and `None` that the outcome is unknown.
    pub(super) fn verify(&self, argv: &[String]) -> Option<(bool, Vec<u8>)> {
        let output = self.command(argv).stdin(Stdio::null()).output().ok()?;
        match output.status.code() {
            Some(0) => Some((true, output.stdout)),
            Some(1) => Some((false, output.stdout)),
            _ => None,
        }
    }

    /// Replaces `{output}` and `{input:NAME}` arguments with retained file locations.
    pub(super) fn expand(
        &self,
        argv: &[String],
        inputs: &BTreeMap<String, String>,
        output: Option<&str>,
    ) -> Vec<String> {
        argv.iter()
            .map(|arg| {
                let cited = match arg
                    .strip_prefix("{input:")
                    .and_then(|rest| rest.strip_suffix('}'))
                {
                    Some(name) => inputs.get(name).map(String::as_str),
                    None if arg == "{output}" => output,
                    None => None,
                };
                cited.map_or_else(
                    || arg.clone(),
                    |cited| self.store.path(cited).display().to_string(),
                )
            })
            .collect()
    }

    fn command(&self, argv: &[String]) -> Command {
        let mut command = Command::new(argv.first().map_or("", String::as_str));
        command
            .args(argv.iter().skip(1))
            .current_dir(&self.record.workdir);
        command
    }

    /// Runs a program, feeding `stdin` when given. Returns whether it exited with status 0,
    /// its standard output, and a bounded description of how it ended.
    pub(super) fn spawn(
        &self,
        argv: &[String],
        stdin: Option<&[u8]>,
    ) -> Result<(bool, Vec<u8>, String), String> {
        let mut child = self
            .command(argv)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("cannot start `{}`: {error}", argv.join(" ")))?;
        if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
            // A validator may exit without reading its input; its exit status still decides.
            let _ = pipe.write_all(bytes);
        }
        let output = child
            .wait_with_output()
            .map_err(|error| error.to_string())?;
        let mut detail = format!("`{}` exited with {}", argv.join(" "), output.status);
        for stream in [&output.stdout, &output.stderr] {
            let text = String::from_utf8_lossy(stream);
            let text = text.trim();
            if !text.is_empty() {
                let end = (0..=DETAIL.min(text.len()))
                    .rev()
                    .find(|&end| text.is_char_boundary(end))
                    .unwrap_or(0);
                detail = format!("{detail}\n{}", &text[..end]);
            }
        }
        Ok((output.status.success(), output.stdout, detail))
    }
}
