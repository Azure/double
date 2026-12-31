//! Starts the pull request watcher with an agent program, as `cargo xtask watch pr-watch`.
//!
//! The task builds the watcher's programs from this checkout and puts their folder first on
//! `PATH`. The watcher then runs unattended in this terminal. It starts the agent program itself
//! for each review, and sets what that agent may use. With `--shortcut`, the task writes a file
//! that opens the same command in a window of its own.

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::hooks::shell_quoted;
use crate::{cargo, package, succeeded, workspace_root};

const USAGE: &str =
    "Usage: cargo xtask watch pr-watch <copilot | claude> [--shortcut [<directory>]]";

/// The watcher's program, which is also the word that selects it.
const PROGRAM: &str = "pr-watch";

/// The packages whose programs the watcher runs.
const PACKAGES: [&str; 5] = [
    "factory-pr-watch",
    "factory-pr-dispatch",
    "factory-runner",
    "factory-prompts-check",
    "factory-contribution-review-check",
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Agent {
    Copilot,
    Claude,
}

impl Agent {
    fn program(self) -> &'static str {
        match self {
            Self::Copilot => "copilot",
            Self::Claude => "claude",
        }
    }
}

/// A system whose desktop opens a script in a terminal window.
#[derive(Clone, Copy)]
enum Platform {
    Windows,
    MacOs,
}

impl Platform {
    const CURRENT: Option<Self> = if cfg!(windows) {
        Some(Self::Windows)
    } else if cfg!(target_os = "macos") {
        Some(Self::MacOs)
    } else {
        None
    };
}

/// Where a shortcut goes.
#[derive(Debug, PartialEq)]
enum Folder {
    Desktop,
    Given(PathBuf),
}

#[derive(Debug, PartialEq)]
struct Options {
    agent: Agent,
    shortcut: Option<Folder>,
}

/// Starts the watcher in this terminal and waits until it ends, or writes a shortcut that does.
///
/// # Errors
///
/// Returns the usage when the arguments are wrong. Returns an error when the checkout isn't on
/// `main`, the build fails, or the watcher can't start or ends with a failure. With `--shortcut`,
/// returns an error on a system other than macOS and Windows, or when the folder doesn't exist or
/// holds something else with the shortcut's name.
pub fn run(args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let options = parse(args).ok_or(USAGE)?;
    match &options.shortcut {
        Some(folder) => {
            let file = write_shortcut(folder, options.agent)?;
            writeln!(io::stdout(), "The shortcut is {}.", file.display())?;
            Ok(())
        }
        None => start(options.agent),
    }
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Options> {
    if args.next()? != PROGRAM {
        return None;
    }
    let agent = match args.next()?.to_str()? {
        "copilot" => Agent::Copilot,
        "claude" => Agent::Claude,
        _ => return None,
    };
    let shortcut = match args.next() {
        None => None,
        Some(option) if option == "--shortcut" => Some(match args.next() {
            None => Folder::Desktop,
            Some(folder) if folder.is_empty() || folder.as_encoded_bytes().starts_with(b"-") => {
                return None;
            }
            Some(folder) => Folder::Given(folder.into()),
        }),
        Some(_) => return None,
    };
    args.next().is_none().then_some(Options { agent, shortcut })
}

fn start(agent: Agent) -> Result<(), Box<dyn Error>> {
    on_main()?;
    let mut build = Command::new(cargo());
    build.args(["build", "--locked"]);
    for package in PACKAGES {
        build.args(["-p", package]);
    }
    let program = package::run_build(build, PROGRAM)?;
    let folder = program.parent().ok_or("the built program has no folder")?;
    let status = Command::new(&program)
        .args(["watch", "--state"])
        .arg(home()?.join(format!("{PROGRAM}-{}", agent.program())))
        .args(["--", agent.program()])
        .current_dir(workspace_root())
        .env("PATH", path_with(folder)?)
        .status()
        .map_err(|error| format!("Could not start {PROGRAM}: {error}."))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{PROGRAM} ended with {status}.").into())
    }
}

/// Fails unless this checkout is on `main`, because the watcher's programs come from its files, and
/// a pull request's branch could change them. It reads only the branch's name, not whether the
/// checkout has changes of its own.
fn on_main() -> Result<(), Box<dyn Error>> {
    let output = Command::new("git")
        .args(["branch", "--show-current"])
        .current_dir(workspace_root())
        .output()?;
    let branch = succeeded(output, "git branch --show-current")?;
    let on = match branch.trim() {
        "main" => return Ok(()),
        "" => "no branch".to_owned(),
        branch => format!("the branch {branch}"),
    };
    Err(format!(
        "{} is on {on}. Start the watcher from a checkout of main, because it runs the programs \
         of the checkout.",
        workspace_root().display()
    )
    .into())
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn path_with(folder: &Path) -> Result<OsString, Box<dyn Error>> {
    let path = env::var_os("PATH").unwrap_or_default();
    let folders = [folder.to_owned()].into_iter();
    Ok(env::join_paths(folders.chain(env::split_paths(&path)))?)
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling keeps the watcher's state and the shortcut in the folders of the person who runs it"
)]
fn home() -> Result<PathBuf, Box<dyn Error>> {
    env::home_dir()
        .filter(|home| home.is_absolute())
        .ok_or_else(|| "This account has no home folder.".into())
}

fn write_shortcut(folder: &Folder, agent: Agent) -> Result<PathBuf, Box<dyn Error>> {
    let platform = Platform::CURRENT
        .ok_or("--shortcut works on macOS and Windows. Start the watcher in a terminal here.")?;
    let folder = match folder {
        Folder::Desktop => desktop(platform)?,
        Folder::Given(folder) => folder.clone(),
    };
    if !folder.is_dir() {
        return Err(format!(
            "{} is not a folder. Name an existing folder after --shortcut.",
            folder.display()
        )
        .into());
    }
    let (name, text) = shortcut(platform, workspace_root(), agent)?;
    let file = folder.join(name);
    create(&file, &text)?;
    Ok(file)
}

/// The desktop folder. Windows can keep it outside the home folder, so the system says where it is.
fn desktop(platform: Platform) -> Result<PathBuf, Box<dyn Error>> {
    if let Platform::MacOs = platform {
        return Ok(home()?.join("Desktop"));
    }
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
             [Environment]::GetFolderPath('Desktop')",
        )
        .output()?;
    let text = succeeded(output, "powershell")?;
    let folder = Path::new(text.trim_start_matches('\u{feff}').trim());
    if !folder.is_absolute() {
        return Err("Windows names no desktop folder. Name a folder after --shortcut.".into());
    }
    Ok(folder.to_owned())
}

/// Writes `text` to a new executable `file`. A shortcut that is already there stays, and anything
/// else with that name, a link included, is an error, so the task never changes what it finds.
fn create(file: &Path, text: &str) -> Result<(), Box<dyn Error>> {
    let failed = |error: io::Error| format!("{} can't be written: {error}.", file.display());
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o755);
    match options.open(file) {
        Ok(mut new) => {
            if let Err(error) = new.write_all(text.as_bytes()) {
                drop(new);
                // Part of a shortcut would stop the next run, and this run made the file.
                let _ = fs::remove_file(file);
                return Err(failed(error).into());
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if is_shortcut(file, text).map_err(failed)? {
                return Ok(());
            }
            Err(format!(
                "{} already exists and is not this shortcut, so the task left it as it is. Remove \
                 it to write the shortcut.",
                file.display()
            )
            .into())
        }
        Err(error) => Err(failed(error).into()),
    }
}

/// Whether `file` is a file that holds `text` and that a person can open as a program.
fn is_shortcut(file: &Path, text: &str) -> io::Result<bool> {
    let found = fs::symlink_metadata(file)?;
    #[cfg(unix)]
    if std::os::unix::fs::PermissionsExt::mode(&found.permissions()) & 0o100 == 0 {
        return Ok(false);
    }
    Ok(found.is_file() && fs::read(file)? == text.as_bytes())
}

/// The name and text of the file that starts the watcher from the checkout at `root` in a new
/// terminal window when a person opens it. The window stays open after a failure, so the person
/// can read it: macOS keeps the window itself, and Windows waits for a key.
fn shortcut(
    platform: Platform,
    root: &Path,
    agent: Agent,
) -> Result<(String, String), Box<dyn Error>> {
    let root = root
        .to_str()
        .filter(|root| !root.contains(['\r', '\n']))
        .ok_or("The checkout's path is not one line of UTF-8, so a shortcut can't hold it.")?;
    let agent = agent.program();
    let name = format!("azure-double-{PROGRAM}-{agent}");
    let task = format!("cargo xtask watch {PROGRAM} {agent}");
    Ok(match platform {
        Platform::Windows => (
            format!("{name}.cmd"),
            // Delayed expansion, which a person can turn on for every window, would change a `!` in
            // the path. `pushd` gives a network folder a drive letter, and `popd` takes it back, but
            // only with command extensions, which a person can turn off.
            format!(
                "@echo off\r\nsetlocal EnableExtensions DisableDelayedExpansion\r\nchcp 65001 >nul\r\n\
                 title {name}\r\npushd \"{}\" && {task}\r\npopd\r\npause\r\n",
                root.replace('%', "%%")
            ),
        ),
        Platform::MacOs => (
            format!("{name}.command"),
            format!("#!/bin/sh\ncd {} && exec {task}\n", shell_quoted(root)),
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn parsed(args: &[&str]) -> Option<Options> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn a_watcher_and_an_agent_are_required() {
        assert_eq!(
            parsed(&["pr-watch", "claude"]),
            Some(Options {
                agent: Agent::Claude,
                shortcut: None,
            })
        );
        for wrong in [
            &[][..],
            &["pr-watch"],
            &["copilot", "pr-watch"],
            &["pr-watch", "other"],
            &["human-review", "claude"],
            &["pr-watch", "copilot", "extra"],
            &["pr-watch", "copilot", "--shortcut", ""],
            &["pr-watch", "copilot", "--shortcut", "--help"],
            &["pr-watch", "copilot", "--shortcut", "folder", "extra"],
        ] {
            assert_eq!(parsed(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn a_shortcut_goes_to_the_desktop_or_a_given_folder() {
        let folder = |args| parsed(args).unwrap().shortcut.unwrap();
        assert_eq!(
            folder(&["pr-watch", "copilot", "--shortcut"]),
            Folder::Desktop
        );
        assert_eq!(
            folder(&["pr-watch", "copilot", "--shortcut", "here"]),
            Folder::Given("here".into())
        );
    }

    #[test]
    fn each_platform_gets_a_file_that_opens_a_terminal() {
        let shortcut =
            |platform, root: &str| shortcut(platform, Path::new(root), Agent::Copilot).unwrap();
        assert_eq!(
            shortcut(Platform::MacOs, "/it's here"),
            (
                "azure-double-pr-watch-copilot.command".to_owned(),
                "#!/bin/sh\ncd '/it'\\''s here' && exec cargo xtask watch pr-watch copilot\n"
                    .to_owned()
            )
        );
        assert_eq!(
            shortcut(Platform::Windows, r"C:\100% mine"),
            (
                "azure-double-pr-watch-copilot.cmd".to_owned(),
                "@echo off\r\nsetlocal EnableExtensions DisableDelayedExpansion\r\nchcp 65001 >nul\r\n\
                 title azure-double-pr-watch-copilot\r\n\
                 pushd \"C:\\100%% mine\" && cargo xtask watch pr-watch copilot\r\n\
                 popd\r\npause\r\n"
                    .to_owned()
            )
        );
    }

    #[test]
    fn a_path_of_two_lines_gets_no_shortcut() {
        let split = Path::new("/one\ntwo");
        let error = shortcut(Platform::MacOs, split, Agent::Claude).unwrap_err();
        assert!(error.to_string().contains("one line"), "{error}");
    }

    #[test]
    fn a_shortcut_never_changes_what_it_finds() {
        let scratch = Scratch::new("watch", "create");
        let file = scratch.path("shortcut");
        create(&file, "text").unwrap();
        create(&file, "text").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "text");

        let error = create(&file, "another").unwrap_err().to_string();
        assert!(error.contains("left it as it is"), "{error}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "text");
    }

    #[test]
    fn a_file_that_cannot_be_written_is_named() {
        let scratch = Scratch::new("watch", "unwritable");
        let file = scratch.path("missing").join("shortcut");
        let error = create(&file, "text").unwrap_err().to_string();
        assert!(error.contains(&file.display().to_string()), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_run_is_not_the_shortcut() {
        use std::os::unix::fs::PermissionsExt as _;

        let scratch = Scratch::new("watch", "mode");
        let file = scratch.path("shortcut");
        create(&file, "text").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        let error = create(&file, "text").unwrap_err().to_string();
        assert!(error.contains("not this shortcut"), "{error}");
    }

    #[cfg(windows)]
    #[test]
    fn windows_names_the_desktop_folder() {
        assert!(desktop(Platform::Windows).unwrap().is_absolute());
    }

    #[cfg(unix)]
    #[test]
    fn a_shortcut_never_writes_through_a_link() {
        let scratch = Scratch::new("watch", "link");
        let link = scratch.path("link");
        let target = scratch.path("target");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        create(&link, "text").unwrap_err();
        assert!(!target.exists());

        fs::write(&target, "text").unwrap();
        create(&link, "text").unwrap_err();
        create(&link, "another").unwrap_err();
        assert_eq!(fs::read_to_string(&target).unwrap(), "text");
    }
}
