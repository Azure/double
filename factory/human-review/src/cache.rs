//! The folder where a developer tool keeps the records and files of the person who runs it.

use std::ffi::OsString;
use std::path::PathBuf;

/// `tool` in Azure Double's cache folder, with `variable` giving each environment variable. That
/// folder is `azure-double` in `$XDG_CACHE_HOME`, or else in the system's cache folder. A path that
/// isn't absolute is ignored, as the XDG Base Directory Specification says. Windows has no
/// separate folder for caches, so there it is `.azure-double` in the home folder, as `.cargo` is.
/// Returns `None` when no variable names an absolute folder.
pub(crate) fn folder(
    tool: &str,
    variable: impl Fn(&'static str) -> Option<OsString>,
) -> Option<PathBuf> {
    let absolute = |name| {
        variable(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let cache = absolute("XDG_CACHE_HOME")
        .map(|cache| cache.join("azure-double"))
        .or_else(|| {
            if cfg!(windows) {
                absolute("USERPROFILE").map(|home| home.join(".azure-double"))
            } else if cfg!(target_os = "macos") {
                absolute("HOME").map(|home| home.join("Library/Caches/azure-double"))
            } else {
                absolute("HOME").map(|home| home.join(".cache/azure-double"))
            }
        })?;
    Some(cache.join(tool))
}
