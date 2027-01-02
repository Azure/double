//! Tests for `cargo xtask pages`, which writes each documentation page that is generated from its
//! sources. Each test runs the built task on a small workspace in the test run's temporary
//! directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

#[path = "support/unpinned.rs"]
mod unpinned;
#[path = "support/vault.rs"]
mod vault;

/// The pages the task writes from this repository's copy of `SOURCES`, in the order it writes
/// them.
const COPIED: [&str; 3] = [
    "docs/client-endpoints.md",
    "docs/cli.md",
    "docs/clients/README.md",
];
/// The sources of the `COPIED` pages that aren't in the task itself.
const SOURCES: [&str; 6] = [
    "tests/acceptance/client-endpoints/cases.json",
    "crates/azure-double/src/cli/cloud/options.json",
    "docs/clients/clients.yaml",
    "docs/services/services.yaml",
    "tests/acceptance/arm/suite.toml",
    SAMPLE,
];
const SAMPLE: &str = "tests/acceptance/arm/azure-cli-sign-in.sh";
const AZURE_CLI: &str = "docs/clients/azure-cli.md";
const ARM: &str = "docs/services/arm/connect.md";
const ARCHITECTURE: &str = "docs/architecture.md";

/// A workspace with this repository's copy of each of `SOURCES`, none of the `COPIED` pages, one
/// crate, and a client page, a service page, and an architecture page whose generated parts are
/// empty, removed when dropped.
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
        for source in SOURCES {
            let path = dir.join(source);
            fs::create_dir_all(path.parent().expect("a source has a folder"))
                .expect("the scratch workspace is created");
            fs::copy(repository().join(source), path).expect("the source is copied");
        }
        let registry = dir.join("docs/services/services.yaml");
        let pinned = fs::read_to_string(&registry).expect("the registry is readable");
        fs::write(&registry, unpinned::without_pins(&pinned)).expect("the registry is written");
        for (path, text) in [
            ("Cargo.toml", "[workspace]\nmembers = [\"crates/tool\"]\n"),
            (
                "crates/tool/Cargo.toml",
                "[package]\nname = \"tool\"\ndescription = \"Does one job.\"\n",
            ),
            (
                AZURE_CLI,
                "# Azure CLI\n\n<!-- sample:start -->\n<!-- sample:end -->\n",
            ),
            (
                ARM,
                "# Azure Resource Manager\n\n<!-- clients:start -->\n<!-- clients:end -->\n",
            ),
            (
                ARCHITECTURE,
                "# Architecture\n\n<!-- crates:start -->\n<!-- crates:end -->\n",
            ),
        ] {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().expect("a file has a folder"))
                .expect("the scratch workspace is created");
            fs::write(path, text).expect("the scratch workspace is created");
        }
        Self { dir }
    }

    fn pages(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("pages")
            .args(args)
            .arg(&self.dir)
            // The management reference builds the workspace's program.
            .env("CARGO_TARGET_DIR", self.dir.join("target"))
            .output()
            .expect("xtask starts")
    }

    fn page(&self, page: &str) -> Option<String> {
        fs::read_to_string(self.dir.join(page)).ok()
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

/// One line for each page, in the order the task writes them: `line` with `{page}` replaced by
/// the page's path.
fn each_page(line: &str) -> String {
    COPIED
        .iter()
        .chain([&AZURE_CLI, &ARM, &ARCHITECTURE])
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
    for page in COPIED {
        let committed = fs::read_to_string(repository().join(page)).expect("the page is readable");
        assert_eq!(
            scratch.page(page).as_deref(),
            Some(committed.replace("\r\n", "\n").as_str()),
            "the committed {page} is the one its sources give"
        );
    }
    for (page, name) in [(AZURE_CLI, "sample"), (ARM, "clients")] {
        let generated = |page: &str| {
            let (_, rest) = page
                .split_once(&format!("<!-- {name}:start -->"))
                .expect("a start");
            let (block, _) = rest
                .split_once(&format!("<!-- {name}:end -->"))
                .expect("an end");
            block.replace("\r\n", "\n")
        };
        let committed = fs::read_to_string(repository().join(page)).expect("the page is readable");
        assert_eq!(
            scratch.page(page).as_deref().map(generated),
            Some(generated(&committed)),
            "the committed text between the {name} comments of {page} is the one its sources give"
        );
    }
    assert_eq!(
        scratch.page(ARCHITECTURE).as_deref(),
        Some(
            "# Architecture\n\n<!-- crates:start -->\n<!-- Generated by `cargo xtask pages` from each crate's Cargo.toml. Don't edit it by hand. -->\n| Crate | Path | Role |\n|---|---|---|\n| `tool` | [crates/tool](../crates/tool) | Does one job. |\n<!-- crates:end -->\n"
        )
    );

    let current = scratch.pages(&[]);
    assert!(current.status.success(), "{}", text(&current));
    assert_eq!(text(&current), each_page("{page} is current."));
}

/// Gives the workspace what the coverage tables and the management reference come from: one pinned
/// service, and an `azure-double` package whose program prints the reference.
fn add_coverage_and_reference_sources(scratch: &Scratch) {
    let registry = scratch
        .page("docs/services/services.yaml")
        .expect("the registry is readable")
        .replacen("services:\n", vault::REGISTRY, 1);
    for (path, text) in [
        ("docs/services/services.yaml", registry.as_str()),
        ("docs/services/specs.json", vault::snapshot!()),
        ("crates/vault-provider/src/lib.rs", vault::ROUTES),
        ("crates/server/tests/vault.rs", vault::TEST),
        (
            "docs/services/vault/coverage.md",
            "# Coverage\n\n<!-- operations:start -->\n<!-- operations:end -->\n",
        ),
        ("docs/api-coverage.md", vault::SUMMARY),
        ("docs/services.md", vault::services!()),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/azure-double\", \"crates/tool\"]\nresolver = \"3\"\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"azure-double\"\nversion = \"0.0.0\"\n\n[[package]]\nname = \"tool\"\nversion = \"0.0.0\"\n",
        ),
        (
            "crates/tool/Cargo.toml",
            "[package]\nname = \"tool\"\ndescription = \"Does one job.\"\n",
        ),
        ("crates/tool/src/lib.rs", ""),
        (
            "crates/azure-double/Cargo.toml",
            "[package]\nname = \"azure-double\"\ndescription = \"Prints a reference.\"\n",
        ),
        (
            "crates/azure-double/src/main.rs",
            "fn main() {\n    print!(\"# Management reference\\n\\nFrom the program.\\n\");\n}\n",
        ),
    ] {
        let path = scratch.dir.join(path);
        fs::create_dir_all(path.parent().expect("a file has a folder"))
            .expect("the scratch workspace is created");
        fs::write(path, text).expect("the scratch workspace is created");
    }
}

#[test]
fn pages_regenerates_a_stale_coverage_table_and_management_reference() {
    const VAULT: &str = "docs/services/vault/coverage.md";
    const REFERENCE: &str = "docs/management-reference.md";
    let scratch = Scratch::new("delegated");
    add_coverage_and_reference_sources(&scratch);
    let pages = |args: &[&str]| scratch.pages(args);
    fs::write(
        scratch.dir.join(REFERENCE),
        "# Management reference\n\nOld.\n",
    )
    .expect("the stale reference is written");

    let stale = pages(&["--check"]);
    assert_eq!(stale.status.code(), Some(1), "{}", text(&stale));
    for problem in [
        "docs/services/vault/coverage.md has a stale operations table.",
        "docs/api-coverage.md has a stale coverage table.",
        "docs/management-reference.md: The page differs from what its sources give.",
    ] {
        assert!(text(&stale).contains(problem), "{}", text(&stale));
    }
    assert_eq!(
        scratch.page(REFERENCE).as_deref(),
        Some("# Management reference\n\nOld.\n"),
        "a check writes nothing"
    );

    let written = pages(&[]);
    assert!(written.status.success(), "{}", text(&written));
    for line in [
        "Wrote the operations table in docs/services/vault/coverage.md.",
        "Wrote the coverage table in docs/api-coverage.md.",
        "Wrote docs/management-reference.md.",
    ] {
        assert!(text(&written).contains(line), "{}", text(&written));
    }
    let table = scratch.page(VAULT).expect("the coverage page is readable");
    assert!(table.contains("SetSecret"), "{table}");
    assert_eq!(
        scratch.page(REFERENCE).as_deref(),
        Some("# Management reference\n\nFrom the program.\n")
    );

    let current = pages(&["--check"]);
    assert!(current.status.success(), "{}", text(&current));
}

#[test]
fn pages_check_fails_when_a_pinned_specification_has_no_snapshot() {
    let scratch = Scratch::new("no-snapshot");
    add_coverage_and_reference_sources(&scratch);
    let written = scratch.pages(&[]);
    assert!(written.status.success(), "{}", text(&written));
    fs::remove_file(scratch.dir.join("docs/services/specs.json")).expect("the snapshot is removed");

    let output = scratch.pages(&["--check"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains("Couldn't read docs/services/specs.json: "),
        "{}",
        text(&output)
    );
}

#[test]
fn pages_refuses_a_service_page_without_client_markers_or_clients() {
    let scratch = Scratch::new("clients");
    let clients = scratch.dir.join("docs/clients/clients.yaml");
    let listed = fs::read_to_string(&clients).expect("the clients are readable");
    fs::write(&clients, listed.replace("[arm, ", "[")).expect("the clients are written");
    let unlisted = scratch.pages(&["--check"]);
    assert!(!unlisted.status.success());
    assert!(
        text(&unlisted).contains("docs/clients/clients.yaml lists no client of the service `arm`"),
        "{}",
        text(&unlisted)
    );

    fs::write(&clients, listed).expect("the clients are written");
    fs::write(scratch.dir.join(ARM), "# Azure Resource Manager\n").expect("the page is written");
    let unmarked = scratch.pages(&["--check"]);
    assert!(!unmarked.status.success());
    assert!(
        text(&unmarked).contains(
            "the page has no `<!-- clients:start -->` and `<!-- clients:end -->` markers"
        ),
        "{}",
        text(&unmarked)
    );
}

#[test]
fn pages_check_refuses_a_client_page_whose_sample_is_stale_missing_or_unmarked() {
    let scratch = Scratch::new("sample");
    let written = scratch.pages(&[]);
    assert!(written.status.success(), "{}", text(&written));
    let refused = |problem: &str| {
        let output = scratch.pages(&["--check"]);
        assert!(!output.status.success());
        let problem = format!("{AZURE_CLI}: {problem}");
        assert!(text(&output).contains(&problem), "{}", text(&output));
    };

    let sample = scratch.dir.join(SAMPLE);
    let current = fs::read_to_string(&sample).expect("the sample is readable");
    fs::write(&sample, format!("{current}az account show\n")).expect("the sample is written");
    refused("The page differs from what its sources give.");
    fs::remove_file(&sample).expect("the sample is removed");
    refused(&format!(
        "The page can't be generated from its sources: {SAMPLE}: "
    ));
    fs::write(&sample, current).expect("the sample is written");

    let clients = scratch.dir.join("docs/clients/clients.yaml");
    let listed = fs::read_to_string(&clients).expect("the clients are readable");
    fs::write(&clients, listed.replace("  sample: ", "  # ")).expect("the clients are written");
    refused(
        "The page can't be generated from its sources: docs/clients/clients.yaml gives no client with the setup `azure-cli.md` a `sample`",
    );
    fs::write(&clients, listed).expect("the clients are written");

    fs::write(scratch.dir.join(AZURE_CLI), "# Azure CLI\n").expect("the page is written");
    refused(
        "The page can't be generated from its sources: the page has no `<!-- sample:start -->` and `<!-- sample:end -->` markers",
    );
}

#[test]
fn pages_copies_a_sample_without_a_file_extension() {
    let scratch = Scratch::new("bare-sample");
    let bare = SAMPLE.strip_suffix(".sh").expect("a shell script");
    fs::rename(scratch.dir.join(SAMPLE), scratch.dir.join(bare)).expect("the sample is renamed");
    let clients = scratch.dir.join("docs/clients/clients.yaml");
    let listed = fs::read_to_string(&clients).expect("the clients are readable");
    fs::write(&clients, listed.replace(SAMPLE, bare)).expect("the clients are written");

    let output = scratch.pages(&[]);
    assert!(output.status.success(), "{}", text(&output));
    let page = scratch.page(AZURE_CLI).expect("the page is readable");
    assert!(page.contains("\n```\n#!/bin/sh\n"), "{page}");
}

#[test]
fn pages_replaces_a_stale_page_without_writing_into_its_old_file() {
    let scratch = Scratch::new("replace");
    let widgets = scratch.dir.join("docs/services/widgets");
    fs::create_dir_all(&widgets).expect("the service folder is created");
    let stale = "# Widgets\n\n<!-- table:reads:start -->\n<!-- table:reads:end -->\n";
    let page = widgets.join("widgets.md");
    fs::write(&page, stale).expect("the page is written");
    #[cfg(unix)]
    fs::set_permissions(&page, std::os::unix::fs::PermissionsExt::from_mode(0o640))
        .expect("a mode");
    // A second name for the page, outside the folders the task writes in.
    let outside = scratch.dir.join("outside.md");
    fs::hard_link(&page, &outside).expect("a second name");
    fs::write(
        widgets.join("widgets.yaml"),
        "operations:\n  reads:\n    heading: Route\n    items:\n      - method: GET\n        path: /widgets\n        summary: Lists the widgets.\n        behavior: Returns them.\n",
    )
    .expect("the YAML is written");

    let output = scratch.pages(&[]);
    assert!(output.status.success(), "{}", text(&output));
    let written = fs::read_to_string(&page).expect("the page is readable");
    assert!(written.contains("/widgets"), "{written}");
    assert_eq!(fs::read_to_string(&outside).expect("readable"), stale);
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::MetadataExt::mode(&fs::metadata(&page).expect("metadata")) & 0o777,
        0o640,
        "the permissions are kept"
    );
    assert_eq!(fs::read_dir(&widgets).expect("listed").count(), 2);
}

#[test]
fn pages_check_fails_naming_each_stale_page_and_writes_nothing() {
    let scratch = Scratch::new("check");
    let before = scratch.page(ARCHITECTURE);
    let stale = scratch.pages(&["--check"]);
    assert_eq!(stale.status.code(), Some(1), "{}", text(&stale));
    assert_eq!(
        text(&stale),
        each_page(
            "{page}: The page differs from what its sources give. Run `cargo xtask pages` and commit the result."
        )
    );
    for page in COPIED {
        assert_eq!(scratch.page(page), None, "a check writes nothing");
    }
    assert_eq!(scratch.page(ARCHITECTURE), before, "a check writes nothing");

    let written = scratch.pages(&[]);
    assert!(written.status.success(), "{}", text(&written));
    let current = scratch.pages(&["--check"]);
    assert!(current.status.success(), "{}", text(&current));
    assert_eq!(text(&current), "The generated pages are current.\n");
}

#[test]
fn pages_fails_on_a_long_or_multiline_description_and_writes_no_table() {
    let scratch = Scratch::new("long");
    let before = scratch.page(ARCHITECTURE);
    for (description, problem) in [
        (
            format!("\"{}\"", "a".repeat(81)),
            "is 81 characters long, and the crate table of docs/architecture.md allows 80",
        ),
        (
            "\"\"\"\nDoes one job.\nThen another.\n\"\"\"".to_owned(),
            "has a line break, which the crate table of docs/architecture.md doesn't allow",
        ),
    ] {
        fs::write(
            scratch.dir.join("crates/tool/Cargo.toml"),
            format!("[package]\nname = \"tool\"\ndescription = {description}\n"),
        )
        .expect("the manifest is written");
        let output = scratch.pages(&[]);
        assert_eq!(output.status.code(), Some(1), "{}", text(&output));
        assert!(
            text(&output).contains(&format!(
                "crates/tool/Cargo.toml: `description` {problem}. Write one short sentence, and put the detail in the crate's `//!` documentation."
            )),
            "{}",
            text(&output)
        );
        assert_eq!(scratch.page(ARCHITECTURE), before, "no table is written");
    }
}

#[test]
fn pages_check_fails_on_a_crate_without_a_description() {
    let scratch = Scratch::new("undescribed");
    let written = scratch.pages(&[]);
    assert!(written.status.success(), "{}", text(&written));
    fs::write(
        scratch.dir.join("crates/tool/Cargo.toml"),
        "[package]\nname = \"tool\"\n",
    )
    .expect("the manifest is written");
    let output = scratch.pages(&["--check"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert_eq!(
        text(&output),
        format!(
            "{ARCHITECTURE}: The page can't be generated from its sources: crates/tool/Cargo.toml has no `description`, which the crate table of {ARCHITECTURE} shows as the crate's role. Fix the sources, then run `cargo xtask pages`.\n"
        )
    );
}

#[test]
fn pages_rejects_another_option_or_a_second_root() {
    let scratch = Scratch::new("arguments");
    let before = scratch.page(ARCHITECTURE);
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
    for page in COPIED {
        assert_eq!(scratch.page(page), None, "a rejected run writes nothing");
    }
    assert_eq!(
        scratch.page(ARCHITECTURE),
        before,
        "a rejected run writes nothing"
    );
}

#[cfg(unix)]
#[test]
fn pages_refuses_a_linked_page_and_leaves_its_target_unchanged() {
    let scratch = Scratch::new("linked");
    let folder = scratch.dir.join("docs/services/widgets");
    fs::create_dir_all(&folder).expect("the service folder is created");
    fs::write(folder.join("widgets.yaml"), "operations: {}\n").expect("the YAML is written");
    let outside = scratch.dir.join("outside.md");
    fs::write(&outside, "# Outside\n").expect("the target is written");
    std::os::unix::fs::symlink(&outside, folder.join("widgets.md")).expect("a link");

    for args in [&[][..], &["--check"][..]] {
        let output = scratch.pages(args);
        assert_eq!(output.status.code(), Some(1), "{}", text(&output));
        assert!(
            text(&output).contains(
                "docs/services/widgets/widgets.md: This is a link or isn't a regular file."
            ),
            "{}",
            text(&output)
        );
    }
    assert_eq!(
        fs::read_to_string(&outside).expect("the target is readable"),
        "# Outside\n"
    );
}

#[cfg(unix)]
#[test]
fn pages_refuses_a_page_behind_a_linked_folder_and_a_folder_in_its_place() {
    let scratch = Scratch::new("linked-folder");
    let services = scratch.dir.join("docs/services");
    let outside = scratch.dir.join("outside");
    fs::create_dir_all(&services).expect("the services folder is created");
    fs::create_dir_all(&outside).expect("the outside folder is created");
    fs::write(outside.join("widgets.yaml"), "operations: {}\n").expect("the YAML is written");
    fs::write(outside.join("widgets.md"), "# Outside\n").expect("the page is written");
    std::os::unix::fs::symlink(&outside, services.join("widgets")).expect("a link");
    let gadgets = services.join("gadgets");
    fs::create_dir_all(gadgets.join("gadgets.md")).expect("a folder in the page's place");
    fs::write(gadgets.join("gadgets.yaml"), "operations: {}\n").expect("the YAML is written");

    let output = scratch.pages(&["--check"]);
    let out = text(&output);
    assert_eq!(output.status.code(), Some(1), "{out}");
    for path in ["widgets", "gadgets/gadgets.md"] {
        let finding = format!("docs/services/{path}: This is a link or isn't a regular file.");
        assert!(out.contains(&finding), "{out}");
    }
}

#[cfg(windows)]
#[test]
fn pages_refuses_a_page_behind_a_junction_and_leaves_it_unchanged() {
    let scratch = Scratch::new("junction");
    // Joined a part at a time, because `cmd` reads a forward slash as the start of a switch.
    let services = scratch.dir.join("docs").join("services");
    let outside = scratch.dir.join("outside");
    fs::create_dir_all(&services).expect("the services folder is created");
    fs::create_dir_all(&outside).expect("the outside folder is created");
    let page = "# Widgets\n\n<!-- table:reads:start -->\n<!-- table:reads:end -->\n";
    fs::write(outside.join("widgets.md"), page).expect("the page is written");
    fs::write(
        outside.join("widgets.yaml"),
        "operations:\n  reads:\n    heading: Route\n    items:\n      - method: GET\n        path: /widgets\n        summary: Lists the widgets.\n        behavior: Returns them.\n",
    )
    .expect("the YAML is written");
    let linked = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([services.join("widgets"), outside.clone()])
        .status()
        .expect("cmd starts");
    assert!(linked.success(), "a junction");

    for args in [&[][..], &["--check"][..]] {
        let output = scratch.pages(args);
        assert_eq!(output.status.code(), Some(1), "{}", text(&output));
        assert!(
            text(&output)
                .contains("docs/services/widgets: This is a link or isn't a regular file."),
            "{}",
            text(&output)
        );
    }
    assert_eq!(
        fs::read_to_string(outside.join("widgets.md")).expect("the page is readable"),
        page
    );
}

#[cfg(unix)]
#[test]
fn pages_refuses_a_yaml_file_that_is_a_dangling_link_or_a_folder() {
    let scratch = Scratch::new("odd-yaml");
    let services = scratch.dir.join("docs/services");
    let widgets = services.join("widgets");
    fs::create_dir_all(&widgets).expect("the service folder is created");
    std::os::unix::fs::symlink("missing.yaml", widgets.join("widgets.yaml")).expect("a link");
    let gadgets = services.join("gadgets");
    fs::create_dir_all(gadgets.join("gadgets.yaml")).expect("a folder in the YAML file's place");

    let output = scratch.pages(&["--check"]);
    let out = text(&output);
    assert_eq!(output.status.code(), Some(1), "{out}");
    for path in ["widgets/widgets.yaml", "gadgets/gadgets.yaml"] {
        let finding = format!("docs/services/{path}: This is a link or isn't a regular file.");
        assert!(out.contains(&finding), "{out}");
    }
}

#[cfg(unix)]
#[test]
fn pages_neither_writes_through_a_linked_page_nor_reads_one_without_a_yaml_file() {
    let scratch = Scratch::new("linked-stale");
    let services = scratch.dir.join("docs/services");
    let widgets = services.join("widgets");
    let gadgets = services.join("gadgets");
    fs::create_dir_all(&widgets).expect("the service folder is created");
    fs::create_dir_all(&gadgets).expect("the service folder is created");
    // Markers with no table between them, which the task would fill if it followed the link.
    let page = "# Outside\n\n<!-- table:reads:start -->\n<!-- table:reads:end -->\n";
    let outside = scratch.dir.join("outside.md");
    fs::write(&outside, page).expect("the target is written");
    std::os::unix::fs::symlink(&outside, widgets.join("widgets.md")).expect("a link");
    std::os::unix::fs::symlink(&outside, gadgets.join("gadgets.md")).expect("a link");
    fs::write(
        widgets.join("widgets.yaml"),
        "operations:\n  reads:\n    heading: Route\n    items:\n      - method: GET\n        path: /widgets\n        summary: Lists the widgets.\n        behavior: Returns them.\n",
    )
    .expect("the YAML is written");

    let output = scratch.pages(&[]);
    let out = text(&output);
    assert_eq!(output.status.code(), Some(1), "{out}");
    for path in ["widgets/widgets", "gadgets/gadgets"] {
        let finding = format!("docs/services/{path}.md: This is a link or isn't a regular file.");
        assert!(out.contains(&finding), "{out}");
    }
    assert_eq!(fs::read_to_string(&outside).expect("readable"), page);
}

#[test]
fn pages_refuses_a_second_yaml_file_for_a_readme() {
    let scratch = Scratch::new("two-sources");
    let folder = scratch.dir.join("docs/services/widgets");
    fs::create_dir_all(&folder).expect("the service folder is created");
    for name in ["README.yaml", "reference.yaml"] {
        fs::write(folder.join(name), "operations: {}\n").expect("the YAML is written");
    }
    fs::write(folder.join("README.md"), "# Widgets\n").expect("the page is written");

    for args in [&[][..], &["--check"][..]] {
        let output = scratch.pages(args);
        assert_eq!(output.status.code(), Some(1), "{}", text(&output));
        assert!(
            text(&output).contains(
                "The tables of docs/services/widgets/README.md come from docs/services/widgets/reference.yaml."
            ),
            "{}",
            text(&output)
        );
    }

    // A page whose name is the README's YAML file has no YAML file of its own.
    fs::remove_file(folder.join("README.yaml")).expect("the second YAML is removed");
    fs::write(
        folder.join("reference.md"),
        "<!-- table:reads:start -->\n<!-- table:reads:end -->\n",
    )
    .expect("the page is written");
    let output = scratch.pages(&["--check"]);
    assert!(
        text(&output).contains(
            "docs/services/widgets/reference.yaml holds the tables of docs/services/widgets/README.md."
        ),
        "{}",
        text(&output)
    );
}

#[test]
fn pages_needs_a_behavior_for_each_azure_devops_route() {
    let scratch = Scratch::new("behavior");
    let entry = "operations:\n  reads:\n    heading: Route\n    items:\n      - method: GET\n        path: /w\n        summary: Lists.\n";
    let page = "# Page\n\n<!-- table:reads:start -->\n<!-- table:reads:end -->\n";
    for service in ["azure-devops", "widgets"] {
        let folder = scratch.dir.join("docs/services").join(service);
        fs::create_dir_all(&folder).expect("the service folder is created");
        fs::write(folder.join("routes.yaml"), entry).expect("the YAML is written");
        fs::write(folder.join("routes.md"), page).expect("the page is written");
    }

    let output = scratch.pages(&[]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let out = text(&output);
    assert!(
        out.contains("docs/services/azure-devops/routes.yaml:5: an Azure DevOps operation needs a `behavior`."),
        "{out}"
    );
    assert!(!out.contains("docs/services/widgets/"), "{out}");
}
