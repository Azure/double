//! A stand-in container engine for tests of the build image, shared by the acceptance check's
//! and the `prompts` check's tests, which include this file with `#[path]`.
//!
//! The test binary that includes it serves as the stand-ins. Copied or linked as `podman`, it
//! records each command in the log [`LOG`] names, answers `info` as the engine [`ENGINE`]
//! describes, serves a socket for `system service` unless [`SERVICE`] is `broken`, and runs each
//! cargo command a container would run with the cargo that built the test, in the working
//! directory the check gave the engine, so a command reads and writes real files, and builds in
//! that directory's own `target` folder, as [`fixture_cargo`] says. The run
//! harness's `cargo xtask run` fails with [`REFUSED`], which ends a check before any product
//! starts. With [`SCRIPTS`] set, it runs each `provision.sh` step it is given with bash in a
//! stand-in container, and with [`ONE_MODE`] set too, it copies the clone in as a host that
//! records no file modes would. It keeps the label of each container, image, and volume the check
//! creates in the folder [`STATE`] names, and answers `exists`, `inspect`, and `rm` from it,
//! with the owner [`OWNER`] names in place of each label when that is set. Its `image inspect`
//! fails for [`ABSENT`], reports the layers [`LAYERS`] names, and the labels [`LABELS`] names,
//! for any other local toolchain image, and knows only the base image [`PINS`] names, and the
//! toolchain image's `rustc` reports the version it names. With [`MOVE`] set, the toolchain
//! image's tag moves to another image once its `rustc` ran, and the stand-in keeps the image each
//! provisioning container really started from. With [`EDIT`] set, the `system` step rewrites the
//! Cargo settings file it names, as an edit during provisioning would. It keeps the text of the
//! Cargo settings copied into the provisioning container, and `commit` prints [`PROVISIONED`] as
//! the committed image's ID. With [`BREAK`] set to a command and a folder, the stand-in turns
//! each provisioning log in that folder into a folder once that command has succeeded, so the
//! check's next write to the log fails. Its provisioning container's `rpm -qa` lists the packages
//! [`PACKAGES`] names, and its `ps` lists the container [`IN_USE`] names as running with whatever
//! volume the filter names. Once the file [`NO_CARGO`] names exists, a cargo container that builds
//! the package fails as the engine does when the image has no `cargo`, with status 127. Copied or
//! linked as `cargo` ahead of every other directory on `PATH`, it records that the host's cargo
//! ran and fails.
//! With [`ENGINE_HOST`] set, it finds the source of each input cache mount inside the folder that
//! stands for the engine's host, never at that path on the checker, and it runs the input cache
//! preflight, as [`preflight`] says.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::Value;

/// Where the stand-ins record their commands, one JSON array of arguments per line.
pub(crate) const LOG: &str = "BUILD_IMAGE_TEST_LOG";
/// `remote`, or `local:PATH` for a local engine whose default socket is at `PATH`.
pub(crate) const ENGINE: &str = "BUILD_IMAGE_TEST_ENGINE";
/// `broken` makes the stand-in engine service exit at once.
pub(crate) const SERVICE: &str = "BUILD_IMAGE_TEST_SERVICE";
/// The socket a remote stand-in engine reports.
pub(crate) const REMOTE: &str = "/run/user/1000/podman/podman.sock";
/// What the harness's `start` prints when the stand-in engine refuses it.
pub(crate) const REFUSED: &str = "the stand-in engine starts no harness run";
/// What the broken stand-in service prints.
pub(crate) const BROKEN: &str = "the stand-in service can't listen";
/// The variable that names the toolchain image.
pub(crate) const TOOLCHAIN: &str = "DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE";
/// The toolchain image the tests name.
pub(crate) const STAND_IN_IMAGE: &str = "localhost/stand-in-toolchain:1";
/// An image the stand-in engine doesn't have.
pub(crate) const ABSENT: &str = "localhost/absent-toolchain:1";
/// The stand-in container's folder, where the provisioning steps run.
pub(crate) const SCRIPTS: &str = "BUILD_IMAGE_TEST_SCRIPTS";
/// `644` or `755`: the stand-in copies the clone in at `/build` as a host that records no file
/// modes, such as Windows, would, giving every file that mode, and when it commits the image it
/// writes the mode of each of [`PROBED`] to the stand-in container's `modes` file, one
/// `PATH\tMODE` line each.
pub(crate) const ONE_MODE: &str = "BUILD_IMAGE_TEST_ONE_MODE";
/// The tracked files whose modes the stand-in reports with [`ONE_MODE`]: an executable script and
/// a file that isn't executable.
#[cfg(unix)]
pub(crate) const PROBED: [&str; 2] = [".githooks/pre-commit", "xtask/ci/provision.sh"];
/// Set, `git ls-tree` fails in each provisioning step the stand-in runs, as [`STEP`] says.
pub(crate) const LISTING_FAILS: &str = "BUILD_IMAGE_TEST_LISTING_FAILS";
/// A file creation mask, such as `077`, that each provisioning step the stand-in runs starts with.
pub(crate) const UMASK: &str = "BUILD_IMAGE_TEST_UMASK";
/// The bash that runs the provisioning steps.
pub(crate) const BASH: &str = "BUILD_IMAGE_TEST_BASH";
/// Where the stand-in engine keeps the labels of the resources the check created.
pub(crate) const STATE: &str = "BUILD_IMAGE_TEST_STATE";
/// The run ID the stand-in engine reports in every resource's label in place of its own.
pub(crate) const OWNER: &str = "BUILD_IMAGE_TEST_OWNER";
/// The base image the stand-in engine has and the version the toolchain image's `rustc` reports,
/// tab-separated.
pub(crate) const PINS: &str = "BUILD_IMAGE_TEST_PINS";
/// The toolchain image's layers, comma-separated, in place of [`BASE_LAYERS`] and one more.
pub(crate) const LAYERS: &str = "BUILD_IMAGE_TEST_LAYERS";
/// The base image and toolchain, tab-separated, that the toolchain image's labels claim; unset,
/// it has no labels.
pub(crate) const LABELS: &str = "BUILD_IMAGE_TEST_LABELS";
/// The layers of the base image the stand-in engine has.
const BASE_LAYERS: [&str; 2] = ["sha256:base-1", "sha256:base-2"];
/// The label that marks each engine resource with the check's run ID.
pub(crate) const LABEL: &str = "org.azure.double.acceptance";
/// Set, the toolchain image's tag moves to [`MOVED`] once its `rustc` ran.
pub(crate) const MOVE: &str = "BUILD_IMAGE_TEST_MOVE";
/// The ID the stand-in toolchain image has.
pub(crate) const CHECKED: &str = "sha256:stand-in";
/// The ID the stand-in toolchain image has in place of [`CHECKED`].
pub(crate) const IMAGE_ID: &str = "BUILD_IMAGE_TEST_IMAGE_ID";
/// Set, the provisioning's `crates` step fails and prints its value on standard error. A value
/// that begins with "The input cache" fails with the status the script gives a cache gap, and one
/// that begins with "Error: Cannot connect to Podman" with the status of Podman's own errors.
pub(crate) const CRATES_FAIL: &str = "BUILD_IMAGE_TEST_CRATES_FAIL";
/// When set, `cargo clean` fails as Cargo does when it can't remove an artifact.
pub(crate) const CLEAN_FAILS: &str = "BUILD_IMAGE_TEST_CLEAN_FAILS";
/// What the failed `cargo clean` prints.
pub(crate) const NOT_REMOVED: &str = "error: failed to remove file `/cargo-target/debug/held`";
/// The ID of the image the moved tag names.
const MOVED: &str = "sha256:moved";
/// The Cargo settings file the `system` step rewrites.
pub(crate) const EDIT: &str = "BUILD_IMAGE_TEST_EDIT";
/// The ID the stand-in engine gives the committed image.
pub(crate) const PROVISIONED: &str = "sha256:provisioned";
/// `run` or `commit`, a tab, and the folder whose provisioning logs break once that command ran.
pub(crate) const BREAK: &str = "BUILD_IMAGE_TEST_BREAK";
/// When set, the stand-in engine fails the first `container rm`.
pub(crate) const FAIL_RM: &str = "BUILD_IMAGE_TEST_FAIL_RM";
/// `rustc` or `cargo`: the stand-in engine creates that container, then fails before `--rm`
/// removes it.
pub(crate) const FAIL_CREATED: &str = "BUILD_IMAGE_TEST_FAIL_CREATED";
/// A file. Once it exists, the stand-in engine can't start `cargo` in a container that builds the
/// package and runs its tests: it prints [`NOT_FOUND`] and exits with 127, as Podman does. The
/// first such container creates the file, so without it only the later ones fail.
pub(crate) const NO_CARGO: &str = "BUILD_IMAGE_TEST_NO_CARGO";
/// What the stand-in engine prints when it can't start `cargo`.
pub(crate) const NOT_FOUND: &str = "Error: crun: executable file `cargo` not found in $PATH: No such file or directory: OCI runtime attempted to invoke a command that was not found";

/// The packages the provisioning container's `rpm -qa` lists, in place of [`INSTALLED`].
pub(crate) const PACKAGES: &str = "BUILD_IMAGE_TEST_PACKAGES";
/// The package the provisioning container has installed.
const INSTALLED: &str = "stand-in-package-1";
/// The running container that mounts the volume a `ps` filter names; unset, none does.
pub(crate) const IN_USE: &str = "BUILD_IMAGE_TEST_IN_USE";
/// A folder that stands for the engine's host. Set, the stand-in engine finds the source of each
/// input cache mount inside it, as [`engine_path`] says, and never reads that path on the checker,
/// as a remote engine would not.
pub(crate) const ENGINE_HOST: &str = "BUILD_IMAGE_TEST_ENGINE_HOST";

/// Plays the stand-in this test binary was started as, if any: the engine when its name is
/// `podman`, or the host's cargo, which records that it ran and fails, when its name is `cargo`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub(crate) fn stand_in() -> Option<ExitCode> {
    let exe = env::current_exe().unwrap();
    let args: Vec<String> = env::args().skip(1).collect();
    match exe.file_stem().and_then(|stem| stem.to_str()) {
        Some("podman") => Some(podman(&args)),
        Some("cargo") => {
            record(&[vec!["host-cargo".to_owned()], args].concat());
            Some(ExitCode::from(1))
        }
        _ => None,
    }
}

/// The commands the stand-ins recorded in `log`, each as its arguments.
pub(crate) fn commands(log: &Path) -> Vec<Vec<String>> {
    let text = fs::read_to_string(log).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .map(|args| {
            args.as_array()
                .unwrap()
                .iter()
                .map(|arg| arg.as_str().unwrap().to_owned())
                .collect()
        })
        .collect()
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn record(args: &[String]) {
    let log = PathBuf::from(env::var_os(LOG).unwrap());
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .unwrap();
    writeln!(file, "{}", serde_json::to_string(args).unwrap()).unwrap();
    if let [command, source, target] = args
        && command == "cp"
        && target.ends_with(":/build")
    {
        fs::write(state("record", "build"), source).unwrap();
        let schema = Path::new(source).join("schema.json");
        if schema.is_file() {
            fs::copy(schema, state("record", "schema")).unwrap();
        }
    }
}

/// The Cargo that built the tests, for a fixture workspace: it builds in the workspace's own
/// `target` folder, not in a shared one the tests inherit, such as the `CARGO_TARGET_DIR` that the
/// build image gives its containers. In a shared folder a fixture's binary replaces the
/// repository's binary of the same name, and fixtures whose packages share a name build over each
/// other.
fn fixture_cargo() -> Command {
    let mut cargo = Command::new(env!("CARGO"));
    cargo
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET_DIR");
    cargo
}

/// The stand-in engine.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn podman(args: &[String]) -> ExitCode {
    record(args);
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["info", ..] => {
            let engine = env::var(ENGINE).unwrap();
            match engine.strip_prefix("local:") {
                Some(path) => say(&mut io::stdout(), &format!("false {path}")),
                None => say(&mut io::stdout(), &format!("true {REMOTE}")),
            }
            ExitCode::SUCCESS
        }
        ["system", "service", "--time=0", socket] => {
            if env::var(SERVICE).as_deref() == Ok("broken") {
                say(&mut io::stderr(), BROKEN);
                return ExitCode::from(125);
            }
            serve(Path::new(socket.strip_prefix("unix://").unwrap()))
        }
        ["exec", .., "id", "-u" | "-g", "dev"] => {
            say(&mut io::stdout(), "1000");
            ExitCode::SUCCESS
        }
        ["exec", _, "rpm", "-qa"] | ["ps", "--filter", ..] => listed(words[0]),
        ["run", ..] if preflight_cache(args).is_some() => preflight(args),
        ["run", ..] if fails_created(args, &words) => ExitCode::from(125),
        ["run", "--pull=never", "--rm", .., "rustc", "--version"] => rustc(),
        ["run", "--rm", .., _] if args.iter().any(|arg| arg.contains("dotnet restore")) => {
            sdk_container(args)
        }
        ["run", "--rm", ..] => cargo_container(args, &words),
        ["container" | "image" | "volume", "exists", name] => {
            ExitCode::from(u8::from(!state(words[0], name).exists()))
        }
        ["container" | "image" | "volume", "inspect", name] if state(words[0], name).exists() => {
            inspect(words[0], name)
        }
        ["image", "inspect", image] => toolchain(image),
        ["container", "rm", .., name] if fails_removal(name) => ExitCode::from(125),
        ["container" | "image" | "volume", "rm", .., name] => {
            let _ = fs::remove_file(state(words[0], name));
            ExitCode::SUCCESS
        }
        ["rm", .., name] => {
            let _ = fs::remove_file(state("container", name));
            ExitCode::SUCCESS
        }
        ["rmi", .., name] => {
            let _ = fs::remove_file(state("image", name));
            ExitCode::SUCCESS
        }
        ["run", "--pull=never", "--detach", ..] => provisioning(args, &words),
        ["volume", "create", "--label", label, name] => {
            created("volume", name, label);
            ExitCode::SUCCESS
        }
        ["commit", "--change", change, _, tag] => {
            created("image", tag, change.strip_prefix("LABEL ").unwrap());
            report_modes();
            say(&mut io::stdout(), PROVISIONED);
            break_logs("commit");
            ExitCode::SUCCESS
        }
        ["exec", .., "crates", _, _] if env::var_os(CRATES_FAIL).is_some() => {
            let said = env::var(CRATES_FAIL).unwrap();
            say(&mut io::stderr(), &said);
            if said.starts_with("The input cache") {
                ExitCode::from(69)
            } else if said.starts_with("Error: Cannot connect to Podman") {
                ExitCode::from(125)
            } else {
                ExitCode::FAILURE
            }
        }
        ["exec", ..] if env::var_os(SCRIPTS).is_some() => contained(&words),
        ["cp", source, target] if env::var_os(SCRIPTS).is_some() => {
            copy_in(source, target);
            ExitCode::SUCCESS
        }
        ["exec", .., "system"] if env::var_os(EDIT).is_some() => {
            fs::write(env::var_os(EDIT).unwrap(), "[net]\nretry = 9\n").unwrap();
            ExitCode::SUCCESS
        }
        ["cp", source, target] if target.ends_with("/.cargo/config.toml") => {
            fs::copy(source, state("record", "config")).unwrap();
            ExitCode::SUCCESS
        }
        ["cp" | "exec", ..] => ExitCode::SUCCESS,
        _ => {
            say(
                &mut io::stderr(),
                &format!("the stand-in engine has no {words:?}"),
            );
            ExitCode::from(125)
        }
    }
}

/// Prints what the engine lists: for `exec`, the packages the provisioning container's `rpm -qa`
/// reports, [`PACKAGES`] or [`INSTALLED`]; for `ps`, the running container that mounts the volume
/// the filter names, [`IN_USE`] or none.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn listed(command: &str) -> ExitCode {
    let listed = match command {
        "exec" => Some(env::var(PACKAGES).unwrap_or_else(|_| INSTALLED.to_owned())),
        _ => env::var(IN_USE).ok(),
    };
    if let Some(listed) = listed {
        say(&mut io::stdout(), &listed);
    }
    ExitCode::SUCCESS
}

/// The one type error the stand-in's .NET compiler knows.
pub(crate) const CSHARP_ERROR: &str = "int answer = \"forty-two\";";

/// Plays the SDK container that restores and compiles a .NET program of the tree mounted at
/// `/source`: it fails when a C# source in the program's folder holds [`CSHARP_ERROR`]. It reads
/// its script and arguments as `bash` would. As the engine and `dotnet` do, it prints pull
/// progress to standard error and compile errors to standard output, needs a project named in a
/// folder with several, and compiles what `#if AZURE_DOUBLE_TEST` holds only in the `Test`
/// configuration.
fn sdk_container(args: &[String]) -> ExitCode {
    say(&mut io::stderr(), "Trying to pull the SDK image...");
    let volumes = options(args, "--volume");
    let source = volumes
        .iter()
        .find_map(|volume| volume.strip_suffix(":/source:ro"))
        .unwrap();
    let at = args.iter().position(|arg| arg == "-euc").unwrap();
    // The argument after the script is `$0`.
    let arguments = args.get(at + 3..).unwrap_or_default();
    let Some(commands) = shell_commands(&args[at + 1], arguments) else {
        say(
            &mut io::stdout(),
            "bash: unexpected EOF looking for a quote",
        );
        return ExitCode::from(2);
    };
    let cd = commands.iter().find(|words| words[0] == "cd").unwrap();
    if cd.len() != 2 {
        say(&mut io::stdout(), "bash: line 1: cd: too many arguments");
        return ExitCode::from(1);
    }
    let project = Path::new(source).join(cd[1].strip_prefix("/build/").unwrap());
    let dotnet = |task: &str| {
        commands
            .iter()
            .find(|words| words.starts_with(&["dotnet".to_owned(), task.to_owned()]))
    };
    let (Some(restore), Some(build)) = (dotnet("restore"), dotnet("build")) else {
        say(
            &mut io::stdout(),
            "bash: the quoting left no command to run",
        );
        return ExitCode::from(1);
    };
    let named = |words: &[String]| words.iter().find(|word| word.ends_with(".csproj")).cloned();
    if [restore, build]
        .into_iter()
        .filter_map(|words| named(words))
        .any(|file| file.starts_with('-'))
    {
        say(
            &mut io::stdout(),
            "MSBUILD : error MSB1001: Unknown switch.",
        );
        return ExitCode::from(1);
    }
    if [restore, build]
        .into_iter()
        .filter_map(|words| named(words))
        .any(|file| !project.join(file).is_file())
    {
        say(
            &mut io::stdout(),
            "MSBUILD : error MSB1009: no such project",
        );
        return ExitCode::from(1);
    }
    let files: Vec<_> = fs::read_dir(project)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    let has = |file: &Path, wanted: &str| file.extension().is_some_and(|found| found == wanted);
    let projects = files.iter().filter(|file| has(file, "csproj")).count();
    if projects > 1 && named(restore).is_none() {
        say(
            &mut io::stdout(),
            "MSBUILD : error MSB1011: more than one project file",
        );
        return ExitCode::from(1);
    }
    let test = build.windows(2).any(|pair| pair == ["-c", "Test"]);
    for file in files.iter().filter(|file| has(file, "cs")) {
        let mut source = fs::read_to_string(file).unwrap();
        if !test && let Some((before, _)) = source.split_once("#if AZURE_DOUBLE_TEST") {
            source = before.to_owned();
        }
        if source.contains(CSHARP_ERROR) {
            say(
                &mut io::stdout(),
                "Program.cs(1,14): error CS0029: Cannot implicitly convert type 'string' to 'int'",
            );
            return ExitCode::from(1);
        }
    }
    ExitCode::SUCCESS
}

/// The words of each `&&` command of `script`, with the quotes and the parameters `$1` and
/// `${1:+word}` that `arguments` give, as `bash` reads them. `None` for a quote left open.
fn shell_commands(script: &str, arguments: &[String]) -> Option<Vec<Vec<String>>> {
    let parameter = |digit: char| {
        let at = digit.to_digit(10).unwrap() as usize;
        arguments.get(at - 1).cloned().unwrap_or_default()
    };
    let mut commands = vec![Vec::new()];
    let mut word: Option<String> = None;
    let mut chars = script.chars().peekable();
    let mut expanding = false;
    while let Some(next) = chars.next() {
        let words = commands.last_mut().unwrap();
        match next {
            ' ' => words.extend(word.take()),
            '&' if chars.next_if_eq(&'&').is_some() => {
                words.extend(word.take());
                commands.push(Vec::new());
            }
            '\'' | '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        end if end == next => break,
                        '$' if next == '"' => word.push_str(&parameter(chars.next()?)),
                        other => word.push(other),
                    }
                }
            }
            '$' if chars.next_if_eq(&'{').is_some() => {
                let value = parameter(chars.next()?);
                chars.next_if_eq(&':')?;
                chars.next_if_eq(&'+')?;
                if value.is_empty() {
                    chars.by_ref().find(|end| *end == '}')?;
                } else {
                    expanding = true;
                }
            }
            '}' if expanding => expanding = false,
            '$' => {
                for (index, part) in parameter(chars.next()?).split(' ').enumerate() {
                    if index > 0 {
                        words.extend(word.take());
                    }
                    word.get_or_insert_default().push_str(part);
                }
            }
            other => word.get_or_insert_default().push(other),
        }
    }
    commands.last_mut().unwrap().extend(word);
    Some(commands)
}

/// Runs the cargo container that `args`, `words` as text, describes with the fixture's cargo, in
/// the clone the check copied in when the container works in the image's clone. It refuses
/// `xtask run`, and it can't start the package build once the file [`NO_CARGO`] names exists. It
/// removes nothing for `cargo clean`: the stand-in has no build cache to clean, and the fixture's
/// cargo would clean the test's own.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn cargo_container(args: &[String], words: &[&str]) -> ExitCode {
    if words.ends_with(&["test", "--workspace", "--locked"])
        && let Some(gone) = env::var_os(NO_CARGO)
    {
        if Path::new(&gone).exists() {
            say(&mut io::stderr(), NOT_FOUND);
            return ExitCode::from(127);
        }
        fs::write(gone, "").unwrap();
    }
    let at = words.iter().position(|word| *word == "cargo").unwrap();
    if words[at + 1] == "clean" {
        if env::var_os(CLEAN_FAILS).is_some() {
            say(&mut io::stderr(), NOT_REMOVED);
            return ExitCode::from(101);
        }
        return ExitCode::SUCCESS;
    }
    if words[at + 1..]
        .windows(2)
        .any(|pair| pair == ["xtask", "run"])
    {
        say(&mut io::stderr(), REFUSED);
        return ExitCode::from(1);
    }
    let mut cargo = fixture_cargo();
    if words[at + 1] == "metadata" {
        cargo.env("CARGO_NET_OFFLINE", "true");
    }
    // A container in the image's clone runs in the clone the check copied in. It mounts no part
    // of the worktree, which tells it apart from one in a worktree that is itself at `/build`.
    let worktree = options(args, "--volume").iter().any(|v| v.ends_with(":ro"));
    if options(args, "--workdir") == ["/build"] && !worktree {
        cargo.current_dir(fs::read_to_string(state("record", "build")).unwrap());
    }
    let status = cargo.args(&words[at + 1..]).status().unwrap();
    ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1))
}

/// Whether the run that `args`, `words` as text, describes fails after the engine created its
/// container, which `--rm` then doesn't remove: when [`FAIL_CREATED`] names it, `rustc` for the
/// probe or `cargo` for a cargo container.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn fails_created(args: &[String], words: &[&str]) -> bool {
    let container = match words {
        [.., "rustc", "--version"] => "rustc",
        ["run", "--rm", ..] => "cargo",
        _ => return false,
    };
    if env::var(FAIL_CREATED).as_deref() != Ok(container) {
        return false;
    }
    let name = &options(args, "--name")[0];
    created("container", name, &options(args, "--label")[0]);
    fs::write(state("record", "left"), name).unwrap();
    say(
        &mut io::stderr(),
        &format!("the stand-in engine created {name} and then failed"),
    );
    true
}

/// Whether removing the container `name` fails: only the first removal, when [`FAIL_RM`] is set.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn fails_removal(name: &str) -> bool {
    let failed = state("record", "rm-failed");
    if env::var_os(FAIL_RM).is_none() || failed.exists() {
        return false;
    }
    fs::write(failed, name).unwrap();
    say(
        &mut io::stderr(),
        &format!("the stand-in engine can't remove {name} this time"),
    );
    true
}

/// Starts the stand-in provisioning container that `args`, `words` as text, describe, and keeps
/// the image it really started from, which is another when the tag it names has moved.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn provisioning(args: &[String], words: &[&str]) -> ExitCode {
    created(
        "container",
        &options(args, "--name")[0],
        &options(args, "--label")[0],
    );
    let at = words.iter().position(|word| *word == "sleep").unwrap();
    let image = match words[at - 1] {
        STAND_IN_IMAGE if state("record", "moved").exists() => MOVED,
        STAND_IN_IMAGE => CHECKED,
        image => image,
    };
    fs::write(state("record", "provisioned-from"), image).unwrap();
    if let Some(dir) = env::var_os(SCRIPTS) {
        let cache = options(args, "--volume");
        if let Some(cache) = cache.first() {
            let cache = cache.strip_suffix(":/input-cache:ro").unwrap();
            let host = env::var_os(ENGINE_HOST).map(PathBuf::from);
            let cache = engine_path(host.as_deref(), cache);
            fs::write(
                Path::new(&dir).join("cache"),
                cache.to_string_lossy().as_bytes(),
            )
            .unwrap();
        }
    }
    break_logs("run");
    ExitCode::SUCCESS
}

/// Where the engine's host keeps `source`, the path a mount names: inside `host`, at the path
/// below its root, or, without a host, at `source` itself.
pub(crate) fn engine_path(host: Option<&Path>, source: &str) -> PathBuf {
    let Some(host) = host else {
        return PathBuf::from(source);
    };
    let below: PathBuf = Path::new(source)
        .components()
        .filter(|part| matches!(part, Component::Normal(_)))
        .collect();
    host.join(below)
}

/// The source of the read-only input cache mount of the `run` command `args` when it starts the
/// input cache preflight: a container that removes itself, has no network, and runs a shell, as
/// [`shell_at`] finds it.
fn preflight_cache(args: &[String]) -> Option<&str> {
    let preflight = args.iter().any(|arg| arg == "--rm")
        && args.iter().any(|arg| arg == "--network=none")
        && shell_at(args).is_some();
    let source = args
        .windows(2)
        .filter(|pair| pair[0] == "--volume")
        .find_map(|pair| pair[1].strip_suffix(":/input-cache:ro"));
    source.filter(|_| preflight)
}

/// Where the preflight's shell is in the `run` command `args`: `bash -c` with its script, or
/// `bash -s`, which reads its script from standard input.
fn shell_at(args: &[String]) -> Option<usize> {
    args.windows(2)
        .position(|pair| pair[0] == "bash" && (pair[1] == "-c" || pair[1] == "-s"))
}

/// Runs the input cache preflight that `args` describe, as the engine whose host [`ENGINE_HOST`]
/// names would: its shell, the bash [`BASH`] names or else the first on `PATH`, with the
/// arguments after it unchanged, in the folder where that host keeps the mount's source. Each
/// `/input-cache` path in a `bash -c` script names that folder. With `--interactive`, the shell
/// reads, unchanged, the bytes this stand-in got on standard input, which the stand-in keeps in
/// its record as `preflight-input`; without it, the shell reads nothing. The container carries
/// its label while the shell runs and is gone after, as `--rm` leaves it.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn preflight(args: &[String]) -> ExitCode {
    let host = env::var_os(ENGINE_HOST).map(PathBuf::from);
    let source = engine_path(host.as_deref(), preflight_cache(args).unwrap());
    let name = options(args, "--name").first().cloned();
    let label = options(args, "--label").first().cloned();
    if let (Some(name), Some(label)) = (&name, &label)
        && label.starts_with(&format!("{LABEL}="))
    {
        created("container", name, label);
    }
    let at = shell_at(args).unwrap();
    let mut shell = Command::new(env::var_os(BASH).unwrap_or_else(|| "bash".into()));
    shell.current_dir(&source);
    if args[at + 1] == "-c" {
        shell
            .arg("-c")
            .arg(at_cache(&args[at + 2], &posix(&source)))
            .args(&args[at + 3..]);
    } else {
        shell.args(&args[at + 1..]);
    }
    let input = args[..at]
        .iter()
        .any(|arg| arg == "--interactive")
        .then(|| {
            let mut bytes = Vec::new();
            io::stdin().read_to_end(&mut bytes).unwrap();
            fs::write(state("record", "preflight-input"), &bytes).unwrap();
            bytes
        });
    shell.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = shell.spawn().unwrap();
    if let Some(bytes) = input {
        // A shell that ends before it reads all its input closes the pipe; its status says why.
        let _ = child.stdin.take().unwrap().write_all(&bytes);
    }
    let status = child.wait().unwrap();
    if let Some(name) = &name {
        let _ = fs::remove_file(state("container", name));
    }
    ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1))
}

/// `script` with each whole path `/input-cache` as `cache`, and a longer name that ends or
/// begins with it, such as `$HOME/.cargo/input-cache`, as it was.
fn at_cache(script: &str, cache: &str) -> String {
    const MOUNT: &str = "/input-cache";
    let word = |c: char| c.is_alphanumeric() || "._-".contains(c);
    let mut out = String::new();
    let mut rest = script;
    while let Some(at) = rest.find(MOUNT) {
        out.push_str(&rest[..at]);
        rest = &rest[at + MOUNT.len()..];
        let whole = !out.ends_with(word) && !rest.starts_with(word);
        out.push_str(if whole { cache } else { MOUNT });
    }
    out + rest
}

/// `path` as the bash that runs the stand-in's scripts reads it: on Windows, Git's bash, in the
/// form `/c/...`.
fn posix(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    match text.split_once(":/") {
        Some((drive, rest)) if cfg!(windows) && drive.len() == 1 => {
            format!("/{}/{rest}", drive.to_ascii_lowercase())
        }
        _ => text,
    }
}

/// When [`BREAK`] names `command`, turns each provisioning log in the folder it names, or in a
/// folder within it, into a folder, so the check can no longer append to it. Where the check holds the log open, the
/// replacement may not take, and its writes then still succeed.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn break_logs(command: &str) {
    let Ok(target) = env::var(BREAK) else { return };
    let (at, dir) = target.split_once('\t').unwrap();
    if at != command {
        return;
    }
    let dir = Path::new(dir);
    // The folder's own logs, and those one folder down, where a run without a report keeps its
    // log in a folder named after its run ID.
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            paths.extend(
                fs::read_dir(&path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
        }
        paths.push(path);
    }
    for path in paths {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with("provision-")
            && path.extension() == Some(std::ffi::OsStr::new("log"))
            && path.is_file()
        {
            let _ = fs::remove_file(&path).and_then(|()| fs::create_dir(&path));
        }
    }
}

/// The file where the stand-in engine keeps the label of its `kind` resource `name`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn state(kind: &str, name: &str) -> PathBuf {
    let file: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let dir = PathBuf::from(env::var_os(STATE).unwrap()).join(kind);
    fs::create_dir_all(&dir).unwrap();
    dir.join(file)
}

/// Keeps the run ID that `label`, `LABEL=ID`, gives the `kind` resource `name`.
fn created(kind: &str, name: &str, label: &str) {
    let id = label.strip_prefix(LABEL).and_then(|l| l.strip_prefix('='));
    fs::write(state(kind, name), id.unwrap()).unwrap();
}

/// Prints the `kind` resource `name` as `inspect` does, with its label in the place the
/// engine reports it.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn inspect(kind: &str, name: &str) -> ExitCode {
    let id = env::var(OWNER).unwrap_or_else(|_| fs::read_to_string(state(kind, name)).unwrap());
    let labels = serde_json::json!({ LABEL: id });
    let data = match kind {
        "volume" => serde_json::json!([{ "Labels": labels }]),
        _ => serde_json::json!([{ "Config": { "Labels": labels } }]),
    };
    say(&mut io::stdout(), &data.to_string());
    ExitCode::SUCCESS
}

/// Prints what the toolchain image's `rustc --version` reports: the version [`PINS`] names.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn rustc() -> ExitCode {
    if env::var_os(MOVE).is_some() {
        fs::write(state("record", "moved"), MOVED).unwrap();
    }
    let pins = env::var(PINS).unwrap();
    let channel = pins.split_once('\t').unwrap().1;
    say(
        &mut io::stdout(),
        &format!("rustc {channel} (stand-in 2026-01-01)"),
    );
    ExitCode::SUCCESS
}

/// Prints the local `image` as `image inspect` does: the base image [`PINS`] names with
/// [`BASE_LAYERS`], or a toolchain image with the layers of [`LAYERS`] and the labels of
/// [`LABELS`]. It fails for [`ABSENT`] and any other image.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn toolchain(image: &str) -> ExitCode {
    let pins = env::var(PINS).unwrap();
    let data = if image == pins.split_once('\t').unwrap().0 {
        serde_json::json!([{ "Id": "sha256:base", "RootFS": { "Layers": BASE_LAYERS } }])
    } else if image != ABSENT && image.starts_with("localhost/") {
        let layers: Vec<String> = match env::var(LAYERS) {
            Ok(layers) => layers.split(',').map(str::to_owned).collect(),
            Err(_) => [&BASE_LAYERS[..], &["sha256:toolchain"]]
                .concat()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        };
        let labels = env::var(LABELS).ok().map(|labels| {
            let (base, channel) = labels.split_once('\t').unwrap();
            serde_json::json!({
                "org.azure.double.base": base,
                "org.azure.double.toolchain": channel,
            })
        });
        serde_json::json!([{
            "Id": env::var(IMAGE_ID).unwrap_or_else(|_| CHECKED.to_owned()),
            "RootFS": { "Layers": layers },
            "Config": { "Labels": labels },
        }])
    } else {
        say(
            &mut io::stderr(),
            &format!("Error: {image}: image not known"),
        );
        return ExitCode::from(125);
    };
    say(&mut io::stdout(), &data.to_string());
    ExitCode::SUCCESS
}

/// The stand-in container's folder: the clone copied in at `/build`, dev's home, the tool
/// stand-ins, and the sources they recorded.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn container() -> PathBuf {
    PathBuf::from(env::var_os(SCRIPTS).unwrap())
}

/// Copies `source` where the stand-in container keeps `target`'s path.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn copy_in(source: &str, target: &str) {
    let path = target.split_once(':').unwrap().1;
    let dir = container();
    if path == "/build" {
        fs::write(dir.join("build"), source).unwrap();
        if let Some(mode) = env::var_os(ONE_MODE) {
            let mode = u32::from_str_radix(&mode.to_string_lossy(), 8).unwrap();
            one_mode(Path::new(source), mode);
        }
    } else {
        let home = path.strip_prefix("/home/dev/").unwrap();
        let to = dir.join("home").join(home);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(source, to).unwrap();
    }
}

/// Gives every file under `dir`, outside `.git`, the permission bits `mode`.
#[cfg(unix)]
fn one_mode(dir: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() && entry.file_name() != ".git" {
            one_mode(&entry.path(), mode);
        } else if kind.is_file() {
            fs::set_permissions(entry.path(), fs::Permissions::from_mode(mode)).unwrap();
        }
    }
}

/// A host without file modes has none to lose.
#[cfg(not(unix))]
fn one_mode(_: &Path, _: u32) {}

/// With [`SCRIPTS`] and [`ONE_MODE`] set, writes the permission bits of each of [`PROBED`] in the
/// clone at `/build` to the container's `modes` file.
#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn report_modes() {
    use std::os::unix::fs::PermissionsExt;
    if env::var_os(SCRIPTS).is_none() || env::var_os(ONE_MODE).is_none() {
        return;
    }
    let dir = container();
    let build = PathBuf::from(fs::read_to_string(dir.join("build")).unwrap());
    let lines: Vec<String> = PROBED
        .iter()
        .map(|path| {
            let mode = fs::metadata(build.join(path)).unwrap().permissions().mode() & 0o777;
            format!("{path}\t{mode:o}")
        })
        .collect();
    fs::write(dir.join("modes"), lines.join("\n") + "\n").unwrap();
}

/// A host without file modes has none to report.
#[cfg(not(unix))]
fn report_modes() {}

/// Runs a command `exec` gives the stand-in container: a `provision.sh` step runs with bash and
/// the tool stand-ins ahead on `PATH`, with `/build` as the clone and dev's home in the folder.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn contained(words: &[&str]) -> ExitCode {
    let script = "/build/xtask/ci/provision.sh";
    let Some(at) = words.iter().position(|word| *word == script) else {
        return ExitCode::SUCCESS;
    };
    let dir = container();
    let build = fs::read_to_string(dir.join("build")).unwrap();
    let vars: Vec<String> = words[..at].iter().map(|w| (*w).to_owned()).collect();
    let mut command = Command::new(env::var_os(BASH).unwrap());
    command
        .arg("-c")
        .arg(STEP)
        .arg("step")
        .args(&words[at + 1..])
        .env("STEP", words[at + 1])
        .env("STUBS", dir.join("stubs"))
        .env("SOURCES", dir.join("sources"))
        .env("STAND_IN_BUILD", &build)
        .env("STAND_IN_HOME", dir.join("home"))
        .env(
            "STAND_IN_CACHE",
            fs::read_to_string(dir.join("cache")).unwrap_or_default(),
        );
    if env::var_os(LISTING_FAILS).is_some() {
        command.env("STAND_IN_LISTING_FAILS", "1");
    }
    if let Some(mask) = env::var_os(UMASK) {
        command.env("STAND_IN_UMASK", mask);
    }
    for var in options(&vars, "--env") {
        let (name, value) = var.split_once('=').unwrap();
        if name != "HOME" {
            command.env(name, value);
        }
    }
    let status = command.status().unwrap();
    ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1))
}

/// Runs a `provision.sh` step as the stand-in container would: `/build` is the copied clone,
/// `$HOME` is dev's home in the container's folder, the input cache is the folder the check
/// mounted at `/input-cache`, and the tool stand-ins come first on `PATH`. Paths convert to
/// bash's own form where bash is Git's, on Windows. With [`LISTING_FAILS`] set, `git ls-tree`
/// fails, as Git does when it can't read the copied clone, and every other Git command runs. With
/// [`UMASK`] set, the step starts with that file creation mask.
pub(crate) const STEP: &str = r#"
posix() { cygpath -u "$1" 2>/dev/null || printf '%s' "$1"; }
export PATH="$(posix "$STUBS"):$PATH" SOURCES="$(posix "$SOURCES")"
export STAND_IN_BUILD="$(posix "$STAND_IN_BUILD")" HOME="$(posix "$STAND_IN_HOME")"
cd() { if [[ ${1:-} == /build ]]; then builtin cd "$STAND_IN_BUILD"; else builtin cd "$@"; fi; }
export -f cd
if [[ -n ${STAND_IN_UMASK:-} ]]; then umask "$STAND_IN_UMASK"; fi
if [[ -n ${STAND_IN_LISTING_FAILS:-} ]]; then
    git() {
        if [[ ${1:-} == ls-tree ]]; then echo "fatal: stand-in listing failure" >&2; return 128; fi
        command git "$@"
    }
fi
source "$STAND_IN_BUILD/xtask/ci/provision.sh"
if [[ -n $STAND_IN_CACHE ]]; then cache=$(posix "$STAND_IN_CACHE"); fi
main "$@"
"#;

/// Serves `socket` until the check stops the stand-in service.
#[cfg(unix)]
fn serve(socket: &Path) -> ExitCode {
    let _listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

/// Creates `socket` and waits until the check stops the stand-in service. The check takes a
/// socket that exists as served where the standard library has no Unix sockets.
#[cfg(not(unix))]
fn serve(socket: &Path) -> ExitCode {
    fs::write(socket, "").unwrap();
    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

/// The values that follow each `option` in `args`.
pub(crate) fn options(args: &[String], option: &str) -> Vec<String> {
    args.windows(2)
        .filter(|pair| pair[0] == option)
        .map(|pair| pair[1].clone())
        .collect()
}

/// The base image and toolchain, tab-separated, that the worktree at `root` commits.
pub(crate) fn committed_pins(root: &Path) -> String {
    let show = |file: &str| {
        let out = Command::new("git")
            .current_dir(root)
            .args(["show", &format!("HEAD:{file}")])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let toolchain = show("rust-toolchain.toml");
    let channel = toolchain
        .lines()
        .find_map(|line| line.strip_prefix("channel = \""))
        .unwrap()
        .trim_end_matches('"');
    format!("{}\t{channel}", show("xtask/ci/azure-linux-image").trim())
}

/// Writes `line` to `out`, as the program the stand-in plays would print it.
fn say(out: &mut impl Write, line: &str) {
    writeln!(out, "{line}").unwrap();
}
