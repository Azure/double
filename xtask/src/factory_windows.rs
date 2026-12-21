//! Builds the factory programs for Windows as `cargo xtask factory-windows`, in the dev container
//! image, so a Windows machine runs them without a Windows toolchain of its own.
//!
//! The task builds `runner`, `copilot-dispatch`, `prompts`, and `acceptance` for [`TARGET`] and
//! copies each `.exe` into one folder with a notices file. The image provides the target's
//! standard library, the MinGW-w64 libraries the executables link statically, and the linker
//! settings, as `.devcontainer/Containerfile` describes. The executables then depend only on
//! DLLs that Windows itself provides.

use std::error::Error;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{cargo, package, workspace_root};

/// The Rust target the task builds for.
pub const TARGET: &str = "x86_64-pc-windows-gnu";

/// Each program the task builds, with the package that holds it.
pub const PROGRAMS: [(&str, &str); 4] = [
    ("factory-runner", "runner"),
    ("factory-runner", "copilot-dispatch"),
    ("factory-prompts-check", "prompts"),
    ("factory-acceptance-check", "acceptance"),
];

/// The notices file the task writes beside the executables.
pub const NOTICES: &str = "THIRD-PARTY-NOTICES.txt";

/// The license texts of the MinGW-w64 and GCC runtime code that every executable for [`TARGET`]
/// links statically, unchanged from their sources except for trailing whitespace. The image
/// copies these libraries from Rust's `rust-mingw` component, which Rust builds from MinGW-w64
/// runtime 12 and GCC 14.2.
const RUNTIME_LICENSES: [(&str, &str); 3] = [
    (
        "MinGW-w64 runtime: the C runtime start-up code, libmingw32, libmingwex, and the \
         import libraries (COPYING.MinGW-w64-runtime.txt, mingw-w64 v12.0.0)",
        include_str!("notices/mingw-w64-runtime-COPYING.txt"),
    ),
    (
        "winpthreads, the MinGW-w64 POSIX threads library (mingw-w64-libraries/winpthreads/COPYING, \
         mingw-w64 v12.0.0)",
        include_str!("notices/winpthreads-COPYING.txt"),
    ),
    (
        "libgcc and libgcc_eh, the GCC runtime libraries, under the GNU General Public License \
         version 3 with the GCC Runtime Library Exception (COPYING.RUNTIME, GCC 14.2.0)",
        include_str!("notices/gcc-COPYING.RUNTIME.txt"),
    ),
];

const USAGE: &str = "Usage: cargo xtask factory-windows [--out-dir <directory>]";

/// Builds each program in [`PROGRAMS`] for [`TARGET`] and writes the executables and
/// [`NOTICES`] to `target/factory-windows` in the workspace, or to `--out-dir`.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, a build fails, or a file can't be written.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let out_dir = parse(args)?.unwrap_or_else(default_out_dir);
    let mut built = Vec::new();
    for (package, program) in PROGRAMS {
        let mut command = Command::new(cargo());
        command.args([
            "build",
            "--release",
            "--locked",
            "--target",
            TARGET,
            "--package",
            package,
            "--bin",
            program,
        ]);
        let executable = package::run_build(command, program).map_err(|error| {
            format!(
                "{error}\nThe build needs the {TARGET} target, the MinGW-w64 libraries, and the \
                 linker settings of the dev container image. Run the task in that image, as \
                 docs/dev-container.md describes."
            )
        })?;
        built.push((program, executable));
    }
    for path in write_outputs(&out_dir, &built)? {
        writeln!(io::stdout(), "{}", path.display())?;
    }
    Ok(())
}

/// The folder the task writes to without `--out-dir`. It is in the workspace, not Cargo's target
/// directory, so a build in a container whose target directory is elsewhere still writes into
/// the mounted checkout.
fn default_out_dir() -> PathBuf {
    workspace_root().join("target").join("factory-windows")
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Option<PathBuf>, String> {
    let mut args = args.into_iter();
    match (args.next(), args.next(), args.next()) {
        (None, _, _) => Ok(None),
        (Some(flag), Some(value), None) if flag == "--out-dir" => Ok(Some(PathBuf::from(value))),
        _ => Err(USAGE.into()),
    }
}

/// Copies each built executable to `out_dir` as `<program>.exe`, replacing an earlier copy, and
/// writes [`NOTICES`] there. Returns the path of each file it wrote.
fn write_outputs(
    out_dir: &Path,
    built: &[(&str, PathBuf)],
) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    fs::create_dir_all(out_dir)
        .map_err(|error| format!("could not create {}: {error}", out_dir.display()))?;
    let mut written = Vec::new();
    for (program, executable) in built {
        let path = out_dir.join(format!("{program}.exe"));
        // fs::copy also copies the mode, which a mounted Windows folder refuses, so write only
        // the bytes.
        fs::read(executable)
            .and_then(|bytes| fs::write(&path, bytes))
            .map_err(|error| {
                format!(
                    "could not copy {} to {}: {error}",
                    executable.display(),
                    path.display()
                )
            })?;
        written.push(path);
    }
    let path = out_dir.join(NOTICES);
    fs::write(&path, notices()?)
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    written.push(path);
    Ok(written)
}

/// The notices of the runtime code that the executables link statically.
fn notices() -> Result<String, std::fmt::Error> {
    let programs = PROGRAMS
        .iter()
        .map(|(_, program)| format!("{program}.exe"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut text = format!(
        "{programs} were built for {TARGET} by cargo xtask factory-windows. Each links the \
         following runtime code statically, under the licenses below.\n"
    );
    for (heading, body) in RUNTIME_LICENSES {
        write!(text, "\n{}\n{heading}\n\n{body}", "=".repeat(80))?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_default_and_an_output_folder() {
        assert_eq!(parse(Vec::<OsString>::new()), Ok(None));
        assert_eq!(
            parse(["--out-dir".into(), "tools".into()]),
            Ok(Some(PathBuf::from("tools")))
        );
        for args in [
            vec!["--out-dir"],
            vec!["--target", "x"],
            vec!["--out-dir", "a", "b"],
        ] {
            assert_eq!(
                parse(args.into_iter().map(OsString::from)),
                Err(USAGE.to_owned())
            );
        }
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its scratch directories"
    )]
    fn writes_each_executable_and_the_runtime_notices_replacing_an_earlier_copy() {
        let scratch =
            std::env::temp_dir().join(format!("xtask-factory-windows-{}", std::process::id()));
        let _ = fs::remove_dir_all(&scratch);
        let built_dir = scratch.join("built");
        let out_dir = scratch.join("out");
        fs::create_dir_all(&built_dir).unwrap();
        fs::create_dir_all(&out_dir).unwrap();
        fs::write(out_dir.join("runner.exe"), b"stale").unwrap();
        let built: Vec<(&str, PathBuf)> = PROGRAMS
            .iter()
            .map(|(_, program)| {
                let path = built_dir.join(format!("{program}.exe"));
                fs::write(&path, format!("MZ {program}")).unwrap();
                (*program, path)
            })
            .collect();

        let written = write_outputs(&out_dir, &built).unwrap();

        let names: Vec<_> = written
            .iter()
            .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            names,
            [
                "runner.exe",
                "copilot-dispatch.exe",
                "prompts.exe",
                "acceptance.exe",
                NOTICES
            ]
        );
        assert_eq!(fs::read(out_dir.join("runner.exe")).unwrap(), b"MZ runner");
        let text = fs::read_to_string(out_dir.join(NOTICES)).unwrap();
        for needle in [
            "MinGW-w64 runtime licensing",
            "Copyright (c) 2011 mingw-w64 project",
            "GCC RUNTIME LIBRARY EXCEPTION",
        ] {
            assert!(text.contains(needle), "the notices lack {needle:?}");
        }
        fs::remove_dir_all(&scratch).unwrap();
    }
}
