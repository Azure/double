//! Builds the factory programs for Windows as `cargo xtask factory-windows`, in the dev container
//! image, so a Windows machine runs them without a Windows toolchain of its own.
//!
//! The task builds `runner`, `agent-dispatch`, `prompts`, and `acceptance` for [`TARGET`] and
//! copies each `.exe` into one folder with a notices file, which holds the license texts of the
//! runtime code and of every third-party crate the executables link. The image provides the target's
//! standard library, the MinGW-w64 libraries the executables link statically, and the linker
//! settings, as `.devcontainer/Containerfile` describes. The executables then depend only on
//! DLLs that Windows itself provides, and the task reads each executable's import tables and
//! fails when one names any other DLL.

use std::error::Error;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{cargo, notices, package, workspace_root};

/// The Rust target the task builds for.
pub const TARGET: &str = "x86_64-pc-windows-gnu";

/// Each program the task builds, with the package that holds it.
pub const PROGRAMS: [(&str, &str); 4] = [
    ("factory-runner", "runner"),
    ("factory-runner", "agent-dispatch"),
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

/// The DLLs, in lowercase, that every supported Windows version provides and that an executable
/// may import. A name that starts with [`API_SET_PREFIX`] is an API set that Windows resolves.
const WINDOWS_DLLS: [&str; 16] = [
    "advapi32.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "crypt32.dll",
    "iphlpapi.dll",
    "kernel32.dll",
    "msvcrt.dll",
    "ncrypt.dll",
    "ntdll.dll",
    "ole32.dll",
    "oleaut32.dll",
    "secur32.dll",
    "shell32.dll",
    "user32.dll",
    "userenv.dll",
    "ws2_32.dll",
];

/// The prefix of the core API sets that Windows resolves to its own DLLs.
const API_SET_PREFIX: &str = "api-ms-win-core-";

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
        let bytes = fs::read(&executable)
            .map_err(|error| format!("could not read {}: {error}", executable.display()))?;
        for dll in checked_imports(program, &bytes)? {
            writeln!(io::stdout(), "{program}.exe imports {dll}")?;
        }
        built.push((program, executable));
    }
    let mut packages: Vec<&str> = PROGRAMS.iter().map(|(package, _)| *package).collect();
    packages.dedup();
    let crates = notices::for_packages(&workspace_root().join("Cargo.toml"), &packages, &[TARGET])?;
    for path in write_outputs(&out_dir, &built, &crates.text)? {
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
/// writes [`NOTICES`] there, ending with `crates`, the generated entries of the linked crates.
/// Returns the path of each file it wrote.
fn write_outputs(
    out_dir: &Path,
    built: &[(&str, PathBuf)],
    crates: &str,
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
    fs::write(&path, notices(crates)?)
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    written.push(path);
    Ok(written)
}

/// Returns the DLLs that the executable of `program` imports, in lowercase, or an error naming
/// each one outside [`WINDOWS_DLLS`] and the API sets.
fn checked_imports(program: &str, executable: &[u8]) -> Result<Vec<String>, String> {
    let dlls = imports(executable).map_err(|error| format!("{program}.exe: {error}"))?;
    let foreign: Vec<&str> = dlls
        .iter()
        .map(String::as_str)
        .filter(|dll| !is_provided(dll))
        .collect();
    if foreign.is_empty() {
        Ok(dlls)
    } else {
        Err(format!(
            "{program}.exe imports {}, which Windows doesn't provide. The factory programs must run \
             with no DLL beside them, so link that code statically or add the DLL to \
             WINDOWS_DLLS in xtask/src/factory_windows.rs if Windows provides it.",
            foreign.join(", ")
        ))
    }
}

/// Whether every supported Windows version provides `dll`, a name in lowercase.
fn is_provided(dll: &str) -> bool {
    WINDOWS_DLLS.contains(&dll) || dll.starts_with(API_SET_PREFIX)
}

/// Returns the DLLs, in lowercase, that a PE executable imports and Windows doesn't provide.
pub(crate) fn foreign_imports(executable: &[u8]) -> Result<Vec<String>, String> {
    let mut dlls = imports(executable)?;
    dlls.retain(|dll| !is_provided(dll));
    Ok(dlls)
}

/// Reads the names of the DLLs that a PE executable imports, from its import and delay-load
/// import tables, in lowercase, sorted, and without repeats.
fn imports(executable: &[u8]) -> Result<Vec<String>, String> {
    const IMPORT: usize = 1;
    const DELAY_IMPORT: usize = 13;
    let u16_at = |offset: usize| {
        executable
            .get(offset..offset + 2)
            .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
            .ok_or_else(|| "the file ends inside its headers".to_owned())
    };
    let u32_at = |offset: usize| {
        executable
            .get(offset..offset + 4)
            .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .ok_or_else(|| "the file ends inside its headers".to_owned())
    };
    let offset = |value: u32| usize::try_from(value).map_err(|error| error.to_string());
    if executable.get(..2) != Some(b"MZ") {
        return Err("the file isn't a PE executable".into());
    }
    let pe = offset(u32_at(0x3c)?)?;
    if executable.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err("the file has no PE signature".into());
    }
    let sections = usize::from(u16_at(pe + 6)?);
    let optional = pe + 24;
    let table = optional + usize::from(u16_at(pe + 20)?);
    let (count, directories) = match u16_at(optional)? {
        0x20b => (optional + 108, optional + 112),
        0x10b => (optional + 92, optional + 96),
        magic => {
            return Err(format!(
                "the optional header has the unknown magic {magic:#x}"
            ));
        }
    };
    let count = offset(u32_at(count)?)?;
    // Maps an address relative to the image base to its offset in the file.
    let file_offset = |rva: u32| -> Result<usize, String> {
        for section in 0..sections {
            let header = table + section * 40;
            let start = u32_at(header + 12)?;
            let size = u32_at(header + 8)?.max(u32_at(header + 16)?);
            if rva >= start && rva - start < size {
                let raw = u32_at(header + 20)?
                    .checked_add(rva - start)
                    .ok_or_else(|| format!("the address {rva:#x} lies outside the file"))?;
                return offset(raw);
            }
        }
        Err(format!("no section holds the address {rva:#x}"))
    };
    let name_at = |rva: u32| -> Result<String, String> {
        let start = file_offset(rva)?;
        let rest = executable
            .get(start..)
            .ok_or_else(|| "a DLL name lies outside the file".to_owned())?;
        let end = rest
            .iter()
            .position(|byte| *byte == 0)
            .ok_or_else(|| "a DLL name has no end".to_owned())?;
        Ok(String::from_utf8_lossy(&rest[..end]).to_ascii_lowercase())
    };
    let mut dlls = Vec::new();
    for (directory, entry, name) in [(IMPORT, 20, 12), (DELAY_IMPORT, 32, 4)] {
        if directory >= count {
            continue;
        }
        let rva = u32_at(directories + directory * 8)?;
        if rva == 0 {
            continue;
        }
        let mut descriptor = file_offset(rva)?;
        loop {
            let name_rva = u32_at(descriptor + name)?;
            if name_rva == 0 {
                break;
            }
            dlls.push(name_at(name_rva)?);
            descriptor += entry;
        }
    }
    dlls.sort();
    dlls.dedup();
    Ok(dlls)
}

/// The notices of the runtime code that the executables link statically, followed by `crates`.
fn notices(crates: &str) -> Result<String, std::fmt::Error> {
    let programs = PROGRAMS
        .iter()
        .map(|(_, program)| format!("{program}.exe"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut text = format!(
        "{programs} were built for {TARGET} by cargo xtask factory-windows. Each links the \
         runtime code and the Rust crates below statically, under the licenses below.\n"
    );
    for (heading, body) in RUNTIME_LICENSES {
        write!(text, "\n{}\n{heading}\n\n{body}", "=".repeat(80))?;
    }
    write!(text, "\n{crates}")?;
    Ok(text)
}

/// A minimal PE32+ executable whose import table names `dlls`.
#[cfg(test)]
pub(crate) fn executable_importing(dlls: &[&str]) -> Vec<u8> {
    let mut file = vec![0_u8; 0x400];
    let mut put = |offset: usize, bytes: &[u8]| {
        file[offset..offset + bytes.len()].copy_from_slice(bytes);
    };
    put(0, b"MZ");
    put(0x3c, &0x40_u32.to_le_bytes());
    put(0x40, b"PE\0\0");
    put(0x44, &0x8664_u16.to_le_bytes());
    put(0x46, &1_u16.to_le_bytes());
    put(0x54, &0xf0_u16.to_le_bytes());
    put(0x56, &2_u16.to_le_bytes());
    let optional = 0x58;
    put(optional, &0x20b_u16.to_le_bytes());
    put(optional + 108, &16_u32.to_le_bytes());
    put(optional + 112 + 8, &0x1000_u32.to_le_bytes());
    let section = optional + 0xf0;
    put(section + 8, &0x200_u32.to_le_bytes());
    put(section + 12, &0x1000_u32.to_le_bytes());
    put(section + 16, &0x200_u32.to_le_bytes());
    put(section + 20, &0x200_u32.to_le_bytes());
    let mut name = 0x200 + 20 * (dlls.len() + 1);
    for (index, dll) in dlls.iter().enumerate() {
        let rva = u32::try_from(0x1000 + name - 0x200).expect("a short list");
        put(0x200 + index * 20 + 12, &rva.to_le_bytes());
        put(name, dll.as_bytes());
        name += dll.len() + 1;
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn accepts_windows_dlls_and_api_sets() {
        let executable = executable_importing(&[
            "KERNEL32.dll",
            "api-ms-win-core-synch-l1-2-0.dll",
            "ntdll.dll",
        ]);

        assert_eq!(
            checked_imports("runner", &executable),
            Ok(vec![
                "api-ms-win-core-synch-l1-2-0.dll".to_owned(),
                "kernel32.dll".to_owned(),
                "ntdll.dll".to_owned()
            ])
        );
    }

    #[test]
    fn refuses_a_dll_windows_does_not_provide() {
        let executable =
            executable_importing(&["KERNEL32.dll", "libwinpthread-1.dll", "libgcc_s_seh-1.dll"]);

        let error = checked_imports("runner", &executable).unwrap_err();

        assert!(
            error.starts_with(
                "runner.exe imports libgcc_s_seh-1.dll, libwinpthread-1.dll, which Windows \
                 doesn't provide."
            ),
            "{error}"
        );
    }

    #[test]
    fn refuses_a_file_that_is_not_an_executable() {
        assert_eq!(
            checked_imports("runner", b"#!/bin/sh\n"),
            Err("runner.exe: the file isn't a PE executable".to_owned())
        );
    }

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
    fn writes_each_executable_and_the_runtime_notices_replacing_an_earlier_copy() {
        let scratch = Scratch::new("xtask", "factory-windows");
        let built_dir = scratch.path("built");
        let out_dir = scratch.path("out");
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

        let written = write_outputs(&out_dir, &built, "Rust crates\nexample 1.0.0\n").unwrap();

        let names: Vec<_> = written
            .iter()
            .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            names,
            [
                "runner.exe",
                "agent-dispatch.exe",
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
        assert!(text.ends_with("\nRust crates\nexample 1.0.0\n"));
        scratch.remove().expect("the scratch folder is removed");
    }
}
