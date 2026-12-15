//! Which text in a recorded command names a place on the machine that ran the factory, and what
//! the summary shows instead: the state directory as [`STATE`], the working directory as
//! [`WORKDIR`], and any other absolute path as [`PLACEHOLDER`].
use super::{PLACEHOLDER, STATE, WORKDIR};
use crate::run::record::Record;
use std::cmp::Reverse;

/// For each argument of `command`, the runner flag it is the value of. The runner's command line
/// is its program, a command, then `--flag value` pairs, and after `--`, the dispatch program's
/// own command line.
pub(super) fn owners(command: &[String]) -> Vec<Option<&str>> {
    let mut owners = vec![None; command.len()];
    let mut flag = 2;
    while flag + 1 < command.len() && command[flag] != "--" {
        owners[flag + 1] = Some(command[flag].as_str());
        flag += 2;
    }
    owners
}

/// The folders a run's commands name that the summary shows by role: each absolute state
/// directory given after `--state`, and the working directory as recorded and as given after
/// `--workdir`. Each list has the longest folder first, without trailing separators.
#[derive(Debug, Default)]
pub(super) struct Roots {
    state: Vec<String>,
    workdir: Vec<String>,
}

impl Roots {
    /// The folders `record`'s commands name.
    pub(super) fn of(record: &Record) -> Self {
        let mut roots = Self::default();
        if let Some(workdir) = record.workdir.to_str() {
            add(&mut roots.workdir, workdir);
        }
        for invocation in &record.invocations {
            let command = &invocation.command;
            for (arg, owner) in command.iter().zip(owners(command)) {
                match owner {
                    Some("--state") => add(&mut roots.state, arg),
                    Some("--workdir") => add(&mut roots.workdir, arg),
                    _ => {}
                }
            }
        }
        roots
    }

    /// An argument as the summary shows it, whole or as the value after its first `=`: a path in
    /// the state directory starts with [`STATE`], one in the working directory with [`WORKDIR`],
    /// and any other absolute path, or a path starting with `~`, is [`PLACEHOLDER`]. So the
    /// description never names a folder on the machine that ran the factory. Text inside a
    /// longer argument stays as written.
    pub(super) fn shown(&self, arg: &str) -> String {
        if let Some(path) = self.path(arg) {
            return path;
        }
        match arg.split_once('=') {
            Some((name, value)) => match self.path(value) {
                Some(path) => format!("{name}={path}"),
                None => arg.to_owned(),
            },
            None => arg.to_owned(),
        }
    }

    /// `text` as the summary shows it, when it is a path on the machine that ran the factory.
    /// A state directory names it before the working directory does.
    fn path(&self, text: &str) -> Option<String> {
        let roles = [(STATE, &self.state), (WORKDIR, &self.workdir)];
        let rooted = roles.into_iter().find_map(|(role, roots)| {
            roots
                .iter()
                .find_map(|root| under(text, root).map(|rest| format!("{role}{rest}")))
        });
        rooted.or_else(|| local(text).then(|| PLACEHOLDER.to_owned()))
    }
}

/// Adds `folder` to `roots` when it is absolute, without its trailing separators, keeping the
/// longest first. A whole drive or the file system's root isn't added, so it never stands for
/// every path.
fn add(roots: &mut Vec<String>, folder: &str) {
    let folder = folder.trim_end_matches(['/', '\\']);
    if absolute(folder) && !roots.iter().any(|root| root == folder) {
        roots.push(folder.to_owned());
        roots.sort_by_key(|root| Reverse(root.len()));
    }
}

/// What follows `root` in `path`, when `path` is `root` or a path inside it.
fn under<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(root)?;
    (rest.is_empty() || rest.starts_with(['/', '\\'])).then_some(rest)
}

/// Whether `text` names a place on the machine that ran the factory: an absolute path, or the
/// home directory as `~` or a path under it.
fn local(text: &str) -> bool {
    absolute(text) || text == "~" || text.starts_with("~/") || text.starts_with("~\\")
}

/// Whether `text` is an absolute path on some platform: it starts with `/` or `\`, or with a
/// drive such as `C:\` or `C:/`. A switch such as `/c` reads as one too.
fn absolute(text: &str) -> bool {
    match text.as_bytes() {
        [b'/' | b'\\', ..] => true,
        [drive, b':', b'/' | b'\\', ..] => drive.is_ascii_alphabetic(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{Roots, add};

    /// The roots of a run whose state directory and working directory are under the home
    /// directory `/home/operator`.
    fn roots() -> Roots {
        let mut roots = Roots::default();
        add(&mut roots.state, "/home/operator/factory state/");
        add(&mut roots.workdir, "C:\\Users\\operator\\src\\double");
        add(&mut roots.workdir, "/home/operator/src/double");
        roots
    }

    /// A path in the state directory starts with `STATE`, and one in the working directory with
    /// `WORKDIR`, keeping its recorded separators. Any other absolute path, or a path starting
    /// with `~`, as a whole argument or after the first `=`, becomes `<path>` on every platform.
    /// A sibling folder that only starts like a root, a relative path, and text inside a longer
    /// argument stay as they are.
    #[test]
    fn paths_show_by_role_or_as_a_placeholder() {
        let cases = [
            ("/home/operator/factory state", "STATE"),
            (
                "/home/operator/factory state/inputs/a.md",
                "STATE/inputs/a.md",
            ),
            (
                "service=/home/operator/factory state/s.md",
                "service=STATE/s.md",
            ),
            ("/home/operator/factory states/x", "<path>"),
            ("/home/operator/src/double/flow.yaml", "WORKDIR/flow.yaml"),
            ("C:\\Users\\operator\\src\\double\\a\\b", "WORKDIR\\a\\b"),
            ("scope=C:\\Users\\operator\\src\\double", "scope=WORKDIR"),
            ("/home/operator/bin/dispatch", "<path>"),
            ("/opt/factory/bin/dispatch", "<path>"),
            ("C:\\Program Files\\Git\\cmd\\git.exe", "<path>"),
            ("d:/factory/state", "<path>"),
            ("\\\\server\\share\\inputs", "<path>"),
            ("service=/srv/specs/service.md", "service=<path>"),
            ("use-case=C:\\specs\\use-case.md", "use-case=<path>"),
            ("/opt/a=b", "<path>"),
            ("/c", "<path>"),
            ("~", "<path>"),
            ("~/bin/dispatch", "<path>"),
            ("input=~\\inputs\\a.md", "input=<path>"),
            ("~operator", "~operator"),
            (
                "factory/workflows/service-build.yaml",
                "factory/workflows/service-build.yaml",
            ),
            ("scope=scope.txt", "scope=scope.txt"),
            ("see /opt/notes", "see /opt/notes"),
            ("x:y", "x:y"),
            ("--", "--"),
        ];
        let roots = roots();
        for (arg, expected) in cases {
            assert_eq!(roots.shown(arg), expected, "{arg}");
        }
    }

    /// A whole drive, the file system's root, or a relative folder is never a root, so none can
    /// stand for every path. The longest state directory that holds a path names it, and a state
    /// directory names a path before the working directory does.
    #[test]
    fn roots_are_absolute_folders_and_the_state_comes_first() {
        let mut roots = Roots::default();
        for folder in ["/", "C:\\", "C:", "relative/state"] {
            add(&mut roots.state, folder);
        }
        assert!(roots.state.is_empty(), "{roots:?}");
        assert_eq!(roots.shown("C:\\Users\\operator"), "<path>");

        add(&mut roots.state, "/srv/state");
        add(&mut roots.state, "/srv/state/moved");
        add(&mut roots.workdir, "/srv/state/work");
        assert_eq!(roots.shown("/srv/state/moved/a"), "STATE/a");
        assert_eq!(roots.shown("/srv/state/work/a"), "STATE/work/a");
    }
}
