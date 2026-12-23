//! Tests for `cargo xtask pages`, which writes each documentation page that is generated from its
//! sources. Each test runs the built task on a small workspace in the test run's temporary
//! directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

const PAGE: &str = "docs/client-endpoints.md";
const CASES: &str = "tests/acceptance/client-endpoints/cases.json";

/// A workspace with this repository's `cases.json`, removed when dropped.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pages-{name}-{}", process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).expect("a stale scratch workspace is removed");
        }
        for folder in ["docs", "tests/acceptance/client-endpoints"] {
            fs::create_dir_all(dir.join(folder)).expect("the scratch workspace is created");
        }
        fs::copy(repository().join(CASES), dir.join(CASES)).expect("cases.json is copied");
        Self { dir }
    }

    fn pages(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("pages")
            .args(args)
            .arg(&self.dir)
            .output()
            .expect("xtask starts")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn pages_writes_the_page_from_its_sources_and_then_finds_it_current() {
    let scratch = Scratch::new("write");
    let written = scratch.pages(&[]);
    assert!(written.status.success(), "{}", text(&written));
    assert_eq!(text(&written), format!("Wrote {PAGE}.\n"));
    let committed = fs::read_to_string(repository().join(PAGE)).expect("the page is readable");
    assert_eq!(
        fs::read_to_string(scratch.dir.join(PAGE)).expect("the page is written"),
        committed.replace("\r\n", "\n"),
        "the committed page is the one cases.json gives"
    );

    let current = scratch.pages(&[]);
    assert!(current.status.success(), "{}", text(&current));
    assert_eq!(text(&current), format!("{PAGE} is current.\n"));
}

#[test]
fn pages_check_fails_naming_a_stale_page_and_writes_nothing() {
    let scratch = Scratch::new("check");
    fs::write(scratch.dir.join(PAGE), "# Client endpoint probes\n").expect("the page is written");
    let stale = scratch.pages(&["--check"]);
    assert_eq!(stale.status.code(), Some(1), "{}", text(&stale));
    assert_eq!(
        text(&stale),
        format!(
            "{PAGE}: The page differs from what its sources give. Run `cargo xtask pages` and commit the result.\n"
        )
    );
    assert_eq!(
        fs::read_to_string(scratch.dir.join(PAGE)).expect("the page is readable"),
        "# Client endpoint probes\n",
        "a check writes nothing"
    );

    let written = scratch.pages(&[]);
    assert!(written.status.success(), "{}", text(&written));
    let current = scratch.pages(&["--check"]);
    assert!(current.status.success(), "{}", text(&current));
    assert_eq!(text(&current), "The generated pages are current.\n");
}

#[test]
fn pages_rejects_another_option_or_a_second_root() {
    let scratch = Scratch::new("arguments");
    for args in [
        &["--write"][..],
        &["other"][..],
        &["--check", "--check"][..],
    ] {
        let output = scratch.pages(args);
        assert_eq!(output.status.code(), Some(1), "{}", text(&output));
        assert!(
            text(&output).contains("Usage: cargo xtask pages [--check] [<workspace root>]"),
            "{}",
            text(&output)
        );
    }
    assert!(
        !scratch.dir.join(PAGE).exists(),
        "a rejected run writes nothing"
    );
}
