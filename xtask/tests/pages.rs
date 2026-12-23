//! Tests for `cargo xtask pages`, which writes each documentation page that is generated from its
//! sources. Each test runs the built task on a small workspace in the test run's temporary
//! directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

/// Each generated page, in the order the task writes it.
const PAGES: [&str; 2] = ["docs/client-endpoints.md", "docs/cli.md"];
/// The sources of the pages that aren't in the task itself.
const SOURCES: [&str; 2] = [
    "tests/acceptance/client-endpoints/cases.json",
    "crates/azure-double/src/cli/cloud/options.json",
];

/// A workspace with this repository's copy of each of `SOURCES` and no pages, removed when dropped.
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
        fs::create_dir_all(dir.join("docs")).expect("the scratch workspace is created");
        for source in SOURCES {
            let path = dir.join(source);
            fs::create_dir_all(path.parent().expect("a source has a folder"))
                .expect("the scratch workspace is created");
            fs::copy(repository().join(source), path).expect("the source is copied");
        }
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

/// One line for each page: `line` with `{page}` replaced by the page's path.
fn each_page(line: &str) -> String {
    PAGES
        .iter()
        .map(|page| line.replace("{page}", page) + "\n")
        .collect()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn pages_writes_each_page_from_its_sources_and_then_finds_it_current() {
    let scratch = Scratch::new("write");
    let written = scratch.pages(&[]);
    assert!(written.status.success(), "{}", text(&written));
    assert_eq!(text(&written), each_page("Wrote {page}."));
    for page in PAGES {
        let committed = fs::read_to_string(repository().join(page)).expect("the page is readable");
        assert_eq!(
            fs::read_to_string(scratch.dir.join(page)).expect("the page is written"),
            committed.replace("\r\n", "\n"),
            "the committed {page} is the one its sources give"
        );
    }

    let current = scratch.pages(&[]);
    assert!(current.status.success(), "{}", text(&current));
    assert_eq!(text(&current), each_page("{page} is current."));
}

#[test]
fn pages_check_fails_naming_each_stale_page_and_writes_nothing() {
    let scratch = Scratch::new("check");
    for page in PAGES {
        fs::write(scratch.dir.join(page), "# Page\n").expect("the page is written");
    }
    let stale = scratch.pages(&["--check"]);
    assert_eq!(stale.status.code(), Some(1), "{}", text(&stale));
    assert_eq!(
        text(&stale),
        each_page(
            "{page}: The page differs from what its sources give. Run `cargo xtask pages` and commit the result."
        )
    );
    for page in PAGES {
        assert_eq!(
            fs::read_to_string(scratch.dir.join(page)).expect("the page is readable"),
            "# Page\n",
            "a check writes nothing"
        );
    }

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
    for page in PAGES {
        assert!(
            !scratch.dir.join(page).exists(),
            "a rejected run writes nothing"
        );
    }
}
