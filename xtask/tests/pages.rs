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
