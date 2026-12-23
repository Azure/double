use std::env;
use std::fmt;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

const HOOK: &str = "DOUBLE_FACTORY_ENGINE_ADMISSION";
const TIMEOUT: &str = "DOUBLE_FACTORY_ENGINE_ADMISSION_TIMEOUT_SECONDS";
const QUEUE_LIMIT: Duration = Duration::from_mins(90);
const RELEASE_LIMIT: Duration = Duration::from_secs(10);
const OUTPUT_LIMIT: usize = 8192;

/// Keeps an operator-configured engine slot through the check and its cleanup.
pub struct EngineAdmission(Option<Lease>);

impl fmt::Debug for EngineAdmission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EngineAdmission").finish_non_exhaustive()
    }
}

impl EngineAdmission {
    /// Acquires a slot when the operator configures a hook. A configured hook that
    /// cannot grant a lease prevents the check from using the engine.
    ///
    /// # Errors
    ///
    /// The hook path must be absolute, and the hook must return one nonempty lease
    /// identifier on stdout and exit successfully.
    #[expect(
        clippy::disallowed_methods,
        reason = "factory tooling reads operator configuration from the environment"
    )]
    pub fn acquire() -> Result<Self, String> {
        let Some(hook) = env::var_os(HOOK).map(PathBuf::from) else {
            return Ok(Self(None));
        };
        if !hook.is_absolute() {
            return Err(format!(
                "engine admission: {HOOK} must name an absolute executable path"
            ));
        }
        let timeout = match env::var(TIMEOUT) {
            Ok(value) => value
                .parse::<u64>()
                .ok()
                .filter(|seconds| *seconds > 0)
                .map(Duration::from_secs)
                .ok_or_else(|| {
                    format!("engine admission: {TIMEOUT} must be a positive number of seconds")
                })?,
            Err(env::VarError::NotPresent) => QUEUE_LIMIT,
            Err(error) => return Err(format!("engine admission: {TIMEOUT}: {error}")),
        };
        let token = invoke(&hook, "acquire", None, timeout)?;
        let token = token.trim_end_matches(['\r', '\n']);
        if token.is_empty() || token.chars().any(char::is_control) {
            return Err(
                "engine admission: acquire must return one nonempty lease identifier".into(),
            );
        }
        Ok(Self(Some(Lease {
            hook,
            token: token.to_owned(),
            timeout: timeout.min(RELEASE_LIMIT),
        })))
    }

    /// Provisions a build image inside the current check's slot.
    ///
    /// # Errors
    ///
    /// Returns an error when the image cannot be provisioned.
    #[expect(
        clippy::unused_self,
        reason = "the caller must hold admission while provisioning"
    )]
    pub fn build_image(
        &self,
        dir: &Path,
        kept: Option<&Path>,
        disable_selinux_labels: bool,
    ) -> Result<(crate::Cargo, crate::Build), String> {
        crate::build_image(dir, kept, disable_selinux_labels)
    }

    /// Releases the slot after cleanup. Preserves a check error if release also fails.
    ///
    /// # Errors
    ///
    /// Returns the check error or the release error if either failed.
    pub fn finish<T>(self, result: Result<T, String>) -> Result<T, String> {
        let Some(lease) = self.0 else {
            return result;
        };
        let released = invoke(&lease.hook, "release", Some(&lease.token), lease.timeout);
        match (result, released) {
            (result, Ok(_)) => result,
            (Ok(_), Err(error)) => Err(error),
            (Err(prior), Err(error)) => Err(format!("{prior}\n{error}")),
        }
    }
}

struct Lease {
    hook: PathBuf,
    token: String,
    timeout: Duration,
}

#[expect(
    clippy::disallowed_methods,
    reason = "a local subprocess needs a monotonic wall-clock deadline"
)]
fn invoke(
    hook: &Path,
    action: &str,
    token: Option<&str>,
    timeout: Duration,
) -> Result<String, String> {
    let failure = |error: &dyn fmt::Display| format!("engine admission: {action}: {error}");
    let expired = || {
        format!(
            "engine admission: {action} timed out after {} seconds",
            timeout.as_secs()
        )
    };
    let start = Instant::now();
    let mut child = Command::new(hook)
        .arg(action)
        .args(token)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| failure(&error))?;
    let stdout = read_pipe(child.stdout.take());
    let stderr = read_pipe(child.stderr.take());
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < timeout => thread::sleep(Duration::from_millis(20)),
            state => {
                let error = match state {
                    Err(error) => failure(&error),
                    Ok(_) => expired(),
                };
                return Err(match child.kill().and_then(|()| child.wait()) {
                    Ok(_) => error,
                    Err(stop) => format!("{error}; cannot stop hook process: {stop}"),
                });
            }
        }
    };
    let read = |pipe: Receiver<io::Result<Vec<u8>>>| {
        let bytes = pipe
            .recv_timeout(timeout.saturating_sub(start.elapsed()))
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => expired(),
                mpsc::RecvTimeoutError::Disconnected => failure(&error),
            })?
            .map_err(|error| failure(&error))?;
        if bytes.len() > OUTPUT_LIMIT {
            return Err(format!(
                "engine admission: {action} output exceeds {OUTPUT_LIMIT} bytes"
            ));
        }
        Ok(bytes)
    };
    let stdout = read(stdout)?;
    let stderr = read(stderr)?;
    if !status.success() {
        let error = String::from_utf8_lossy(&stderr);
        return Err(format!(
            "engine admission: {action} exited with {status}: {}",
            error.trim()
        ));
    }
    String::from_utf8(stdout)
        .map_err(|error| format!("engine admission: {action} returned invalid UTF-8: {error}"))
}

fn read_pipe(pipe: Option<impl Read + Send + 'static>) -> Receiver<io::Result<Vec<u8>>> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = pipe
            .ok_or_else(|| io::Error::other("hook output not piped"))
            .and_then(|pipe| pipe.take((OUTPUT_LIMIT + 1) as u64).read_to_end(&mut bytes));
        let _ = send.send(result.map(|_| bytes));
    });
    receive
}
