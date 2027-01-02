//! Runs both package-install instructions from the acceptance tools Containerfile with stand-ins.

#[path = "../../../../xtask/tests/support/executable.rs"]
mod executable;
#[path = "../../../../xtask/tests/support/scratch.rs"]
mod scratch;

use scratch::Scratch;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const RECIPE: &str = include_str!("../Containerfile");
const RATE_LIMIT: &str =
    ">>> Status code: 429 for https://packages.microsoft.com/azurelinux/package.rpm";
const MIRRORS: &str = "Librepo error: Cannot download package.rpm: All mirrors were tried";

fn stand_in(scratch: &Scratch, name: &str, body: &str) {
    executable::write_executable(
        &scratch.path("bin").join(name),
        &format!("#!/bin/sh\nset -eu\n{body}\n"),
    );
}

fn run_packages(scratch: &Scratch, instruction: &str, outcomes: &[&str]) -> Output {
    fs::create_dir(scratch.path("bin")).expect("create stand-in directory");
    fs::write(scratch.path("outcomes"), outcomes.join("\n")).expect("script tdnf outcomes");
    stand_in(
        scratch,
        "tdnf",
        r#"
printf '%s\n' "$@" >> calls
if [ "$1" = clean ]; then exit 0; fi
attempt=$(cat attempt 2>/dev/null || echo 0)
attempt=$((attempt + 1))
printf '%s\n' "$attempt" > attempt
outcome=$(sed -n "${attempt}p" outcomes)
code=${outcome%%:*}
printf 'stdout attempt %s\n' "$attempt"
printf 'stderr attempt %s\n' "$attempt" >&2
if [ "$outcome" != "$code" ]; then printf '%s\n' "${outcome#*:}" >&2; fi
if [ "$code" -ne 0 ]; then printf '%s\n' "$MIRRORS" >&2; fi
exit "${code:?unscripted install}"
"#,
    );
    stand_in(scratch, "sleep", r#"printf 'sleep\n%s\n' "$@" >> calls"#);
    stand_in(scratch, "uname", "printf '%s\\n' x86_64");
    stand_in(
        scratch,
        "curl",
        r#"printf 'curl\n' >> calls
printf '%s\n' '#!/bin/sh' 'printf "rustup\n" >> calls' > rustup-init"#,
    );
    stand_in(scratch, "sha256sum", "cat >/dev/null");

    // The shell receives the RUN body; provide its build-only bind mount in the scratch directory.
    let body = if let Some(mount) = instruction.strip_prefix("--mount=") {
        let (options, body) = mount.split_once(' ').expect("mount followed by command");
        let option = |prefix| {
            options
                .split(',')
                .find_map(|item| item.strip_prefix(prefix))
                .expect("bind mount option")
        };
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(option("source="));
        fs::copy(source, scratch.path(option("target="))).expect("provide bind mount");
        body
    } else {
        instruction
    };
    run_shell(scratch, body)
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test owns the shell environment and stand-in command path"
)]
fn run_shell(scratch: &Scratch, body: &str) -> Output {
    let path = std::env::var("PATH").unwrap_or_default();
    Command::new("sh")
        .args(["-c", body])
        .current_dir(scratch)
        .env_clear()
        .env("PATH", format!("{}:{path}", scratch.path("bin").display()))
        .env("RUST_TOOLCHAIN", "test")
        .env("MIRRORS", MIRRORS)
        .output()
        .expect("run the package instruction")
}

fn check_case(outcomes: &[&str], waits: &[&str], code: i32) {
    let recipe = RECIPE.replace("\\\r\n", "").replace("\\\n", "");
    let stages = [
        &[
            "install",
            "-y",
            "ca-certificates",
            "curl",
            "gcc",
            "glibc-devel",
        ][..],
        &["install", "-y", "iproute"],
    ];
    let instructions: Vec<_> = recipe
        .lines()
        .filter_map(|line| line.strip_prefix("RUN "))
        .filter(|line| line.contains("&& tdnf clean all"))
        .collect();
    assert_eq!(instructions.len(), stages.len());
    let mut status_failures = Vec::new();
    for (index, (instruction, install)) in instructions.into_iter().zip(stages).enumerate() {
        let scratch = Scratch::new("acceptance-tools", "packages");
        let output = run_packages(&scratch, instruction, outcomes);
        if output.status.code() != Some(code) {
            status_failures.push(format!(
                "stage {index}: expected exit {code}, got {output:?}"
            ));
            continue;
        }
        let mut expected = install.to_vec();
        for wait in waits {
            expected.extend(["sleep", wait]);
            expected.extend(install);
        }
        if code == 0 {
            expected.extend(["clean", "all"]);
            if index == 0 {
                expected.extend(["curl", "rustup"]);
            }
        }
        let calls = fs::read_to_string(scratch.path("calls")).expect("read package calls");
        assert_eq!(calls.lines().collect::<Vec<_>>(), expected, "stage {index}");

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        for (index, outcome) in outcomes.iter().enumerate() {
            let attempt = index + 1;
            assert_eq!(
                stdout.matches(&format!("stdout attempt {attempt}")).count(),
                1
            );
            assert_eq!(
                stderr.matches(&format!("stderr attempt {attempt}")).count(),
                1
            );
            if let Some((_, diagnostic)) = outcome.split_once(':') {
                assert!(stderr.contains(diagnostic), "{stderr}");
            }
        }
        let failed = outcomes
            .iter()
            .filter(|outcome| !outcome.starts_with('0'))
            .count();
        assert_eq!(stderr.matches(MIRRORS).count(), failed, "{stderr}");
        assert_eq!(
            stderr.matches(RATE_LIMIT).count(),
            outcomes
                .iter()
                .filter(|outcome| outcome.contains(RATE_LIMIT))
                .count(),
            "{stderr}",
        );
        scratch
            .remove()
            .expect("remove the test's scratch directory");
    }
    assert!(status_failures.is_empty(), "{}", status_failures.join("\n"));
}

#[test]
fn a_successful_install_is_not_repeated() {
    check_case(&[&format!("0:{RATE_LIMIT}")], &[], 0);
}

#[test]
fn a_rate_limited_install_recovers() {
    check_case(&[&format!("17:{RATE_LIMIT}"), "0"], &["1"], 0);
}

#[test]
fn a_rate_limited_install_stops_at_the_retry_limit() {
    let failures = [17, 18, 19].map(|code| format!("{code}:{RATE_LIMIT}"));
    check_case(&failures.each_ref().map(String::as_str), &["1", "2"], 19);
}

#[test]
fn a_failure_without_an_explicit_rate_limit_stops_immediately() {
    check_case(&["18"], &[], 18);
    check_case(
        &["23:>>> Status code: 503 for https://packages.microsoft.com/azurelinux/package.rpm"],
        &[],
        23,
    );
    check_case(&[&format!("17:{RATE_LIMIT}"), "23"], &["1"], 23);
}
