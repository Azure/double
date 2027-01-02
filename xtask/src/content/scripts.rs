//! The script rule: each tracked script is on the list here, with its reason.
//! AGENTS.md says when a file may be a script. The rule finds a script by its
//! extension, or by a `#!` first line in a file without one.

use super::Finding;

/// The file that lists the allowed scripts, which a finding about the list names.
pub(super) const LIST: &str = "xtask/src/content/scripts.rs";

/// Each script the repository keeps, and why it has to be a script.
pub(super) const ALLOWED: &[(&str, &str)] = &[
    (
        ".githooks/pre-commit",
        "Git runs a pre-commit hook as an executable file.",
    ),
    (
        "factory/com.github.copilot/hooks/session-start.ps1",
        "Copilot runs the plugin's session-start hook with PowerShell on Windows.",
    ),
    (
        "factory/com.github.copilot/hooks/session-start.sh",
        "Copilot runs the plugin's session-start hook with sh on macOS and Linux.",
    ),
    (
        "factory/checks/acceptance/podman-machine.sh",
        "It installs the Rust toolchain in the Podman machine, so it runs before Rust is installed there.",
    ),
    (
        "factory/checks/plugin/install.ps1",
        "It runs the factory README's PowerShell installation steps, so the test drives the commands a person runs.",
    ),
    (
        "tests/acceptance/arm/azure-cli-sign-in.sh",
        "It is the Azure CLI page's sample, and a test runs it with the released Azure CLI inside its own image, which has no Rust.",
    ),
    (
        "tests/acceptance/client-endpoints/azure-cli/probes.sh",
        "It drives the released Azure CLI inside its own image, which has no Rust.",
    ),
    (
        "tests/acceptance/key-vault-endpoint/run.sh",
        "It prepares the offline .NET client container, which has no Rust, and starts Azure Double there before the released clients run.",
    ),
    (
        "xtask/ci/build-args.sh",
        "It reads the base image and Rust toolchain that a Containerfile build needs, so it runs where Rust isn't installed yet: before the dev container exists, and in workflow steps that build images or pass the values to the release job.",
    ),
    (
        "xtask/ci/artifact-scope.sh",
        "It runs in the release artifacts job before the job has built xtask or even pulled an image, so a task would add a build of xtask to the step that decides whether to skip the job.",
    ),
    (
        "xtask/ci/portal-check.sh",
        "It starts the portal check image's containers on the CI runner, in a job that builds no Rust, so a task would add a build of xtask to the job the script shortens.",
    ),
    (
        "xtask/ci/prepare.sh",
        "It installs the Rust toolchain, so it runs before Rust is installed.",
    ),
    (
        "xtask/ci/provision.sh",
        "It prepares the isolated run's container before Rust is installed there.",
    ),
    (
        "xtask/scripts/export-built-in-roles.ps1",
        "A person with an Azure subscription runs it, and it drives their Azure CLI, which is itself a shell program on every platform.",
    ),
];

const EXTENSIONS: [&str; 11] = [
    "sh", "bash", "zsh", "ksh", "csh", "fish", "ps1", "psm1", "psd1", "cmd", "bat",
];

/// Whether `path` names a script by its extension alone, so the rule doesn't
/// need to read it.
pub(super) fn by_name(path: &str) -> bool {
    extension(path).is_some_and(|extension| {
        EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

/// Whether the rule reads `path` to look for a `#!` line: a file whose name
/// has no extension.
pub(super) fn needs_contents(path: &str) -> bool {
    extension(path).is_none()
}

fn extension(path: &str) -> Option<&str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.')
        .and_then(|(stem, extension)| (!stem.is_empty()).then_some(extension))
}

/// Checks one file by its name, or with `contents`, by its name and its first
/// line.
pub(super) fn check(path: &str, contents: Option<&[u8]>) -> Option<Finding> {
    let script = by_name(path)
        || (needs_contents(path) && contents.is_some_and(|bytes| bytes.starts_with(b"#!")));
    (script && !ALLOWED.iter().any(|(allowed, _)| *allowed == path)).then(|| {
        Finding::error(
            path,
            1,
            format!(
                "The file is a script. Write it in Rust, as a cargo xtask task or a factory check. \
                 If it has to be a script, as AGENTS.md describes, add it with its reason to the list \
                 in {LIST}."
            ),
        )
    })
}

/// Finds each listed script that the repository no longer tracks, so the list
/// shrinks when a script goes.
pub(super) fn stale(paths: &[String]) -> Vec<Finding> {
    ALLOWED
        .iter()
        .filter(|(allowed, _)| !paths.iter().any(|path| path == allowed))
        .map(|(allowed, _)| {
            Finding::error(
                LIST,
                1,
                format!("The script list names {allowed}, which Git doesn't track. Remove it from the list."),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_found_by_extension_in_any_case() {
        for path in [
            "a.sh",
            "dir/b.PS1",
            "c.psm1",
            "d.bash",
            "e.cmd",
            "f.bat",
            "g.zsh",
            "h.fish",
        ] {
            assert!(check(path, None).is_some(), "{path}");
        }
    }

    #[test]
    fn a_file_without_an_extension_is_a_script_only_with_a_shebang_line() {
        assert!(needs_contents("bin/run"));
        assert!(check("bin/run", Some(b"#!/bin/sh\necho\n")).is_some());
        assert!(check("bin/run", Some(b"#! /bin/sh\n")).is_some());
        assert!(check("bin/run", Some(b"text\n")).is_none());
        assert!(!needs_contents("src/main.rs"));
        assert!(check("src/main.rs", Some(b"#![allow(unused)]\n")).is_none());
        assert!(check("tests/client.py", Some(b"#!/usr/bin/env python3\n")).is_none());
    }

    #[test]
    fn a_dot_file_has_no_extension() {
        assert!(needs_contents(".gitignore"));
        assert!(!by_name(".sh"));
    }

    #[test]
    fn listed_scripts_pass_and_others_fail() {
        assert!(check("xtask/ci/prepare.sh", None).is_none());
        assert!(check(".githooks/pre-commit", Some(b"#!/bin/sh\n")).is_none());
        let finding = check("xtask/ci/new.sh", None).expect("an unlisted script");
        assert!(finding.to_string().contains(LIST), "{finding}");
    }

    #[test]
    fn a_listed_script_that_git_does_not_track_is_reported() {
        let mut paths: Vec<String> = ALLOWED.iter().map(|(path, _)| (*path).to_owned()).collect();
        assert_eq!(stale(&paths), []);
        paths.retain(|path| path != "xtask/ci/provision.sh");
        let findings = stale(&paths);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].to_string().contains("xtask/ci/provision.sh"));
    }

    #[test]
    fn every_listed_script_gives_a_reason_and_appears_once() {
        for (index, (path, reason)) in ALLOWED.iter().enumerate() {
            assert!(reason.ends_with('.'), "{path}");
            assert!(
                !ALLOWED[..index].iter().any(|(other, _)| other == path),
                "{path}"
            );
        }
    }
}
