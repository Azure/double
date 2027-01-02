//! Reads the macOS and Windows executables of a release, on any machine, without running them.

use super::{u16_at, u32_at};
use crate::{factory_windows, release};

/// The directories of the libraries that macOS provides.
const MACOS_LIBRARIES: [&str; 2] = ["/usr/lib/", "/System/Library/"];

/// Whether `target` is one of [`release::NATIVE_TARGETS`], whose build writes only an archive.
pub fn is_native(target: &str) -> bool {
    release::NATIVE_TARGETS.contains(&target)
}

/// Whether `bytes` is an executable for the native `target`: a 64-bit Mach-O executable for
/// arm64, or a PE executable for x86-64.
pub(super) fn is_executable_for(target: &str, bytes: &[u8]) -> bool {
    if target == release::MACOS_TARGET {
        // The CPU type is CPU_TYPE_ARM64, and the file type is MH_EXECUTE.
        u32_at(bytes, 0) == Some(0xfeed_facf)
            && u32_at(bytes, 4) == Some(0x0100_000c)
            && u32_at(bytes, 12) == Some(2)
    } else {
        let Some(pe) = u32_at(bytes, 0x3c).and_then(|at| usize::try_from(at).ok()) else {
            return false;
        };
        // The characteristics have IMAGE_FILE_EXECUTABLE_IMAGE and not IMAGE_FILE_DLL.
        bytes.starts_with(b"MZ")
            && u32_at(bytes, pe) == Some(u32::from_le_bytes(*b"PE\0\0"))
            && u16_at(bytes, pe.saturating_add(4)) == Some(0x8664)
            && u16_at(bytes, pe.saturating_add(22)).is_some_and(|flags| flags & 0x2002 == 0x2)
    }
}

/// The libraries that the executable `bytes` for the native `target` loads and the operating
/// system doesn't provide. A machine without them couldn't start the executable, though the
/// machine that built it can.
///
/// # Errors
///
/// Returns an error when the executable's list of libraries can't be read.
pub(super) fn foreign_libraries(target: &str, bytes: &[u8]) -> Result<Vec<String>, String> {
    if target == release::MACOS_TARGET {
        let mut libraries = macos_libraries(bytes)
            .ok_or_else(|| "the file ends inside its load commands".to_owned())?;
        libraries.retain(|library| {
            !MACOS_LIBRARIES
                .iter()
                .any(|provided| library.starts_with(provided))
        });
        Ok(libraries)
    } else {
        factory_windows::foreign_imports(bytes)
    }
}

/// The path of each library that the load commands of the 64-bit Mach-O file `bytes` name, or
/// `None` when a command lies outside the file.
fn macos_libraries(bytes: &[u8]) -> Option<Vec<String>> {
    // LC_LOAD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB, and LC_LOAD_UPWARD_DYLIB.
    const LOADS: [u32; 4] = [0xc, 0x8000_0018, 0x8000_001f, 0x8000_0023];
    let mut libraries = Vec::new();
    let mut at: usize = 32;
    for _ in 0..u32_at(bytes, 16)? {
        let size = usize::try_from(u32_at(bytes, at.checked_add(4)?)?).ok()?;
        let command = bytes.get(at..at.checked_add(size.max(8))?)?;
        if LOADS.contains(&u32_at(command, 0)?) {
            let path = command.get(usize::try_from(u32_at(command, 8)?).ok()?..)?;
            let path = path.split(|byte| *byte == 0).next()?;
            libraries.push(String::from_utf8_lossy(path).into_owned());
        }
        at += command.len();
    }
    Some(libraries)
}

/// An executable for the native `target` that loads `libraries`.
#[cfg(test)]
pub(crate) fn test_executable(target: &str, libraries: &[&str]) -> Vec<u8> {
    if target != release::MACOS_TARGET {
        return factory_windows::executable_importing(libraries);
    }
    let count = u32::try_from(libraries.len()).expect("a short list");
    let mut bytes: Vec<u8> = [0xfeed_facf_u32, 0x0100_000c, 0, 2, count, 0, 0, 0]
        .iter()
        .flat_map(|field| field.to_le_bytes())
        .collect();
    for library in libraries {
        let size = (24 + library.len() + 1).next_multiple_of(8);
        let mut command = vec![0; size];
        command[0] = 0xc;
        command[4..8].copy_from_slice(&u32::try_from(size).expect("a short path").to_le_bytes());
        command[8] = 24;
        command[24..24 + library.len()].copy_from_slice(library.as_bytes());
        bytes.extend(command);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::executable_problem;

    const MACOS: &str = release::MACOS_TARGET;
    const WINDOWS: &str = release::WINDOWS_TARGET;

    fn problem(target: &str, bytes: &[u8]) -> Option<String> {
        executable_problem("the file", target, bytes)
    }

    #[test]
    fn accepts_an_executable_that_loads_only_libraries_of_the_operating_system() {
        let system = "/usr/lib/libSystem.B.dylib";
        let framework = "/System/Library/Frameworks/Security.framework/Versions/A/Security";
        let macos = test_executable(MACOS, &[system, framework]);
        assert_eq!(problem(MACOS, &macos), None);
        let windows = test_executable(WINDOWS, &["KERNEL32.dll", "ws2_32.dll"]);
        assert_eq!(problem(WINDOWS, &windows), None);
    }

    #[test]
    fn refuses_an_executable_that_loads_another_library() {
        let brew = "/opt/homebrew/opt/openssl/lib/libssl.3.dylib";
        for (target, own, foreign) in [
            (MACOS, "/usr/lib/libSystem.B.dylib", brew),
            (WINDOWS, "KERNEL32.dll", "vcruntime140.dll"),
        ] {
            assert_eq!(
                problem(target, &test_executable(target, &[own, foreign])),
                Some(format!(
                    "the file holds an executable for {target} that loads {foreign}, which the \
                     operating system doesn't provide."
                ))
            );
        }
    }

    #[test]
    fn refuses_another_kind_of_file() {
        let none = |target| Some(format!("the file holds no executable for {target}."));
        for (target, other) in [(MACOS, WINDOWS), (WINDOWS, MACOS)] {
            for bytes in [
                &b""[..],
                b"MZ",
                b"#!/bin/sh\n",
                &test_executable(other, &[]),
            ] {
                assert_eq!(problem(target, bytes), none(target), "{bytes:?}");
            }
        }
        // An x86-64 Mach-O executable, an arm64 dynamic library, an arm64 PE executable, and a DLL.
        for (target, at, value) in [
            (MACOS, 4, 7),
            (MACOS, 12, 6),
            (WINDOWS, 0x45, 0xaa),
            (WINDOWS, 0x57, 0x20),
        ] {
            let mut bytes = test_executable(target, &[]);
            bytes[at] = value;
            assert_eq!(problem(target, &bytes), none(target), "{at:#x}");
        }
    }

    #[test]
    fn refuses_an_executable_that_ends_early() {
        let macos = test_executable(MACOS, &["/usr/lib/libSystem.B.dylib"]);
        assert_eq!(
            problem(MACOS, &macos[..macos.len() - 1]),
            Some(
                "the file holds an executable whose libraries can't be read: the file ends inside \
                 its load commands."
                    .to_owned()
            )
        );
        let windows = test_executable(WINDOWS, &["KERNEL32.dll"]);
        let error = problem(WINDOWS, &windows[..0x80]).expect("the cut file is refused");
        assert!(error.contains("whose libraries can't be read: "), "{error}");
    }
}
