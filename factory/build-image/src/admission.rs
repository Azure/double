use std::env;
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

const HOOK: &str = "DOUBLE_FACTORY_ENGINE_ADMISSION";

/// Keeps an operator-configured engine slot through the check and its cleanup.
#[derive(Clone)]
pub struct EngineAdmission {
    _lease: Option<Arc<Lease>>,
}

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
            return Ok(Self { _lease: None });
        };
        if !hook.is_absolute() {
            return Err(format!(
                "engine admission: {HOOK} must name an absolute executable path"
            ));
        }
        let token = invoke(&hook, &["acquire"])?;
        let token = token.trim_end_matches(['\r', '\n']);
        if token.is_empty() || token.chars().any(char::is_control) {
            return Err(
                "engine admission: acquire must return one nonempty lease identifier".into(),
            );
        }
        Ok(Self {
            _lease: Some(Arc::new(Lease {
                hook,
                token: token.to_owned(),
            })),
        })
    }
}

struct Lease {
    hook: PathBuf,
    token: String,
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Err(error) = invoke(&self.hook, &["release", &self.token]) {
            let _ = writeln!(io::stderr(), "{error}");
        }
    }
}

fn invoke(hook: &Path, args: &[&str]) -> Result<String, String> {
    let action = args[0];
    let ran = Command::new(hook)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("engine admission: {action}: {error}"))?;
    if !ran.status.success() {
        let error = String::from_utf8_lossy(&ran.stderr);
        return Err(format!(
            "engine admission: {action} exited with {}: {}",
            ran.status,
            error.trim()
        ));
    }
    String::from_utf8(ran.stdout)
        .map_err(|error| format!("engine admission: {action} returned invalid UTF-8: {error}"))
}
