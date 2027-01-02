use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use super::generate::{Generator, Host, run_args};
use super::records::{Files, Source, git};
use super::{command, hook, stale};
use crate::run::Run;
use crate::scratch::Scratch;

const PICTURE: &str = "docs/images/portal-overview.png";
const RECORD: &str = "portal/screenshots/portal-overview.json";
const PAGE_SCRIPT: &str = "portal/pages/management.js";

/// A generator that writes `picture` for every script, or one that's missing a browser.
#[derive(Default)]
struct Fake {
    root: PathBuf,
    missing: bool,
    fails: bool,
    ran: Vec<String>,
}

impl Generator for Fake {
    fn prepare(&mut self) -> Result<(), String> {
        if self.missing {
            Err("no browser".to_owned())
        } else {
            Ok(())
        }
    }

    fn run(&mut self, script: &str) -> Result<(), Box<dyn Error>> {
        self.ran.push(script.to_owned());
        fs::write(self.root.join(PICTURE), "retaken")?;
        // A script takes more pictures than a change affects.
        fs::write(self.root.join("docs/images/portal-other.png"), "retaken")?;
        if self.fails {
            return Err("the capture failed".into());
        }
        Ok(())
    }
}

/// A repository with one committed picture, taken from the sources as committed.
struct Repository {
    scratch: Scratch,
}

impl Repository {
    fn new() -> Self {
        let repository = Self {
            scratch: Scratch::new("xtask-screenshots", "repository"),
        };
        repository.git(&["init", "--quiet", "--template="]);
        for (key, value) in [
            ("user.name", "dev"),
            ("user.email", "dev@example.com"),
            ("commit.gpgsign", "false"),
            ("core.hooksPath", "no-hooks"),
            ("core.autocrlf", "false"),
        ] {
            repository.git(&["config", key, value]);
        }
        repository.write("portal/shell.html", "<html></html>\n");
        repository.write(PAGE_SCRIPT, "draw();\n");
        repository.write("portal/launch.mjs", "// Starts azure-double.\n");
        repository.write("portal/scripts/shots.mjs", "import \"../launch.mjs\";\n");
        repository.write(
            "docs/portal.md",
            "![Overview](images/portal-overview.png)\n",
        );
        repository.write("docs/other.md", "![Other](images/portal-other.png)\n");
        repository.write(PICTURE, "committed");
        repository.write("docs/images/portal-other.png", "committed");
        repository.write(
            RECORD,
            &format!(
                "{{\"file\":\"{PICTURE}\",\"doc\":\"docs/portal.md\",\"page\":\"management.html\",\
                 \"script\":\"portal/scripts/shots.mjs\"}}\n"
            ),
        );
        repository.record();
        repository.git(&["add", "--all"]);
        repository.git(&["commit", "--quiet", "--message", "Start"]);
        repository.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        repository
    }

    fn root(&self) -> &Path {
        &self.scratch.0
    }

    fn git(&self, args: &[&str]) -> String {
        String::from_utf8(git(self.root(), args).expect("git succeeds")).expect("UTF-8")
    }

    fn write(&self, path: &str, contents: &str) {
        let file = self.root().join(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("the folder is made");
        fs::write(file, contents).expect("the file is written");
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).expect("the file is readable")
    }

    /// Writes the picture's current fingerprint into its record.
    fn record(&self) {
        let mut files = Files::new(self.root(), Source::Tree).expect("the files are listed");
        let mut record = files.records().expect("the records are read")[RECORD].clone();
        record.fingerprint = Some(files.fingerprint(&record).expect("a fingerprint"));
        self.write(RECORD, &record.render().expect("the record is written"));
    }

    fn fake(&self, missing: bool) -> Fake {
        Fake {
            root: self.root().to_owned(),
            missing,
            fails: false,
            ran: Vec::new(),
        }
    }

    fn hook(&self) -> String {
        let mut out = Vec::new();
        hook(self.root(), &mut out).expect("the hook succeeds");
        String::from_utf8(out).expect("UTF-8")
    }

    fn command(&self, fake: &mut Fake) -> Result<String, Box<dyn Error>> {
        let mut out = Vec::new();
        command(self.root(), false, fake, &mut out)?;
        Ok(String::from_utf8(out)?)
    }

    fn staged(&self) -> String {
        self.git(&["diff", "--cached", "--name-only"])
    }
}

#[test]
fn the_hook_only_lists_the_picture_that_a_commit_puts_out_of_date() {
    let repository = Repository::new();
    let before = repository.read(RECORD);
    repository.write(PAGE_SCRIPT, "draw(2);\n");
    repository.git(&["add", PAGE_SCRIPT]);

    let output = repository.hook();

    assert!(output.contains(PICTURE), "{output}");
    assert_eq!(repository.read(PICTURE), "committed");
    assert_eq!(repository.read(RECORD), before);
    assert_eq!(repository.staged(), format!("{PAGE_SCRIPT}\n"));
}

#[test]
fn the_hook_lists_the_picture_once_for_each_state_of_its_inputs() {
    let repository = Repository::new();
    repository.write(PAGE_SCRIPT, "draw(2);\n");
    repository.git(&["add", PAGE_SCRIPT]);

    let first = repository.hook();
    let again = repository.hook();
    repository.write(PAGE_SCRIPT, "draw(3);\n");
    repository.git(&["add", PAGE_SCRIPT]);
    let changed = repository.hook();

    assert!(first.contains(PICTURE), "{first}");
    assert!(
        first.contains("It's fine to commit without them."),
        "{first}"
    );
    assert_eq!(again, "");
    assert!(changed.contains(PICTURE), "{changed}");
    assert_eq!(repository.read(PICTURE), "committed");
    assert_eq!(repository.staged(), format!("{PAGE_SCRIPT}\n"));
}

#[test]
fn the_hook_is_silent_for_matching_fingerprints_and_older_staleness() {
    let repository = Repository::new();
    // Line endings don't change the fingerprint.
    repository.write(PAGE_SCRIPT, "draw();\r\n");
    repository.git(&["add", PAGE_SCRIPT]);
    assert_eq!(repository.hook(), "");

    repository.write(PAGE_SCRIPT, "draw(2);\n");
    repository.git(&["add", PAGE_SCRIPT]);
    repository.git(&["commit", "--quiet", "--message", "Stale"]);
    repository.write("notes.txt", "unrelated\n");
    repository.git(&["add", "notes.txt"]);
    assert_eq!(repository.hook(), "");
}

#[test]
fn a_failed_capture_leaves_no_picture_that_was_missing_before_it() {
    let repository = Repository::new();
    fs::remove_file(repository.root().join(PICTURE)).expect("the picture is removed");
    let mut fake = repository.fake(false);
    fake.fails = true;

    repository
        .command(&mut fake)
        .expect_err("the capture failed");

    assert_eq!(fake.ran.len(), 1);
    assert!(!repository.root().join(PICTURE).exists());
}

/// Takes the picture from a changed input, then puts the input back as it was.
fn take_then_revert() -> Repository {
    let repository = Repository::new();
    repository.write(PAGE_SCRIPT, "draw(2);\n");
    repository
        .command(&mut repository.fake(false))
        .expect("the picture is taken");
    repository.write(PAGE_SCRIPT, "draw();\n");
    repository
}

#[test]
fn the_command_takes_a_picture_again_when_its_inputs_are_reverted() {
    let repository = take_then_revert();

    let taken = repository
        .command(&mut repository.fake(false))
        .expect("the picture is taken");

    assert!(taken.contains(&format!("Wrote {PICTURE}")), "{taken}");
}

#[test]
fn the_hook_lists_a_picture_taken_from_inputs_that_the_commit_lacks() {
    let repository = take_then_revert();
    repository.git(&["add", "--all"]);

    let output = repository.hook();

    assert!(output.contains(PICTURE), "{output}");
}

#[test]
fn the_command_takes_what_the_change_affects() {
    let repository = Repository::new();
    let mut fake = repository.fake(false);
    let unchanged = repository.command(&mut fake).expect("nothing to take");
    assert!(unchanged.contains("affects no picture"), "{unchanged}");

    repository.write(PAGE_SCRIPT, "draw(2);\n");
    let missing = repository
        .command(&mut repository.fake(true))
        .expect_err("there is no browser")
        .to_string();
    assert!(missing.contains("no browser"), "{missing}");
    assert!(missing.contains(PICTURE), "{missing}");

    let taken = repository.command(&mut fake).expect("the picture is taken");
    assert!(taken.contains(&format!("Wrote {PICTURE}")), "{taken}");
    let again = repository.command(&mut fake).expect("nothing to take");
    assert!(again.contains("affects no picture"), "{again}");
}

#[test]
fn the_command_takes_an_affected_picture_whose_record_has_no_fingerprint() {
    let repository = Repository::new();
    let mut files = Files::new(repository.root(), Source::Tree).expect("the files are listed");
    let mut record = files.records().expect("the records are read")[RECORD].clone();
    record.fingerprint = None;
    repository.write(RECORD, &record.render().expect("the record is written"));
    repository.git(&["commit", "--all", "--quiet", "--message", "Unrecorded"]);
    repository.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let mut fake = repository.fake(false);
    let unchanged = repository.command(&mut fake).expect("nothing to take");
    assert!(unchanged.contains("affects no picture"), "{unchanged}");

    repository.write(PAGE_SCRIPT, "draw(2);\n");
    let taken = repository.command(&mut fake).expect("the picture is taken");

    assert!(taken.contains(&format!("Wrote {PICTURE}")), "{taken}");
}

#[test]
fn the_command_resolves_a_conflicted_record_and_deletes_an_unused_picture() {
    let repository = Repository::new();
    let record = repository.read(RECORD);
    repository.write(
        RECORD,
        &format!("<<<<<<< ours\n{record}=======\n{{}}\n>>>>>>> theirs\n"),
    );
    repository.write("docs/other.md", "# Other\n");
    let unused = "portal/screenshots/portal-other.json";
    repository.write(
        unused,
        "{\"file\":\"docs/images/portal-other.png\",\"doc\":\"docs/other.md\"}\n",
    );

    let output = repository
        .command(&mut repository.fake(false))
        .expect("the command succeeds");

    assert_eq!(repository.read(PICTURE), "retaken");
    assert_eq!(repository.read(RECORD), record);
    assert!(output.contains("No page shows"), "{output}");
    assert!(!repository.root().join(unused).exists());
    assert!(
        !repository
            .root()
            .join("docs/images/portal-other.png")
            .exists()
    );
}

#[test]
fn the_command_refuses_a_script_that_does_not_use_the_real_executable() {
    let repository = Repository::new();
    let server = "import \"../tests/fixture-server.mjs\";\n";
    for (script, reason) in [
        (
            format!("import \"../launch.mjs\";\n{server}"),
            "loads portal/tests/fixture-server.mjs",
        ),
        (
            "// Draws the page itself.\n".to_owned(),
            "doesn't import azure-double's launcher",
        ),
    ] {
        repository.write("portal/scripts/shots.mjs", &script);
        let mut fake = repository.fake(false);
        let mut out = Vec::new();

        let error = command(repository.root(), true, &mut fake, &mut out)
            .expect_err("the source is refused")
            .to_string();

        assert!(error.contains(reason), "{error}");
        assert_eq!(fake.ran, Vec::<String>::new());
        assert_eq!(repository.read(PICTURE), "committed");
    }
}

#[test]
fn a_record_that_names_an_output_outside_the_picture_folders_changes_no_file() {
    let repository = Repository::new();
    let outside = repository.root().with_extension("outside.png");
    fs::write(&outside, "outside").expect("the file is written");
    let absolute = outside.to_string_lossy().replace('\\', "/");
    let climbing = format!("../{}", outside.file_name().unwrap().to_string_lossy());
    repository.write("victim.png", "victim");
    repository.write("docs/images/notes.txt", "notes");
    // An unused record, which the command would otherwise delete with its picture.
    repository.write("docs/other.md", "# Other\n");
    repository.write(
        "portal/screenshots/portal-other.json",
        "{\"file\":\"docs/images/portal-other.png\",\"doc\":\"docs/other.md\"}\n",
    );
    let bad = "portal/screenshots/zz-bad.json";
    for file in [
        absolute.as_str(),
        climbing.as_str(),
        "victim.png",
        "docs/images/../../victim.png",
        "docs/images/notes.txt",
        "docs/images/nested/a.png",
        "docs\\images\\a.png",
    ] {
        let record = serde_json::json!({ "file": file, "doc": "docs/portal.md" });
        repository.write(bad, &record.to_string());

        let error = repository
            .command(&mut repository.fake(false))
            .expect_err("the record is rejected")
            .to_string();

        assert!(error.contains(bad), "{file}: {error}");
        assert_eq!(fs::read_to_string(&outside).unwrap(), "outside", "{file}");
        assert_eq!(repository.read("victim.png"), "victim", "{file}");
        assert_eq!(repository.read("docs/images/notes.txt"), "notes", "{file}");
        assert_eq!(repository.read("docs/images/portal-other.png"), "committed");
        assert!(repository.root().join(bad).exists(), "{file}");
    }
    fs::remove_file(outside).expect("the file is removed");
}

#[cfg(unix)]
#[test]
fn a_record_whose_picture_resolves_outside_the_folders_changes_no_file() {
    let repository = Repository::new();
    repository.write("elsewhere/a.png", "elsewhere");
    fs::create_dir_all(repository.root().join("docs/services/x")).unwrap();
    std::os::unix::fs::symlink(
        repository.root().join("elsewhere"),
        repository.root().join("docs/services/x/images"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        repository.root().join("elsewhere/a.png"),
        repository.root().join("docs/images/portal-link.png"),
    )
    .unwrap();
    for file in [
        "docs/services/x/images/a.png",
        "docs/images/portal-link.png",
    ] {
        let record = serde_json::json!({ "file": file, "doc": "docs/portal.md" });
        repository.write("portal/screenshots/zz-bad.json", &record.to_string());

        repository
            .command(&mut repository.fake(false))
            .expect_err("the record is rejected");

        assert_eq!(repository.read("elsewhere/a.png"), "elsewhere", "{file}");
    }
}

#[test]
fn cleanup_keeps_a_picture_that_a_reference_definition_links() {
    let repository = Repository::new();
    repository.write(
        "docs/other.md",
        "![Other][other]\n\n[other]: images/portal-other.png\n",
    );
    repository.write(
        "portal/screenshots/portal-other.json",
        "{\"file\":\"docs/images/portal-other.png\",\"doc\":\"docs/other.md\",\
         \"uncovered\":true}\n",
    );

    let output = repository
        .command(&mut repository.fake(false))
        .expect("the command succeeds");

    assert!(!output.contains("No page shows"), "{output}");
    assert_eq!(repository.read("docs/images/portal-other.png"), "committed");
}

#[test]
fn cleanup_keeps_a_picture_whose_destination_is_on_the_next_line() {
    for doc in [
        "![Other][other]\n\n[other]:\n  images/portal-other.png\n",
        "> ![Other][other]\n>\n> [other]:\n> images/portal-other.png\n",
        "![Other](\nimages/portal-other.png)\n",
    ] {
        let repository = Repository::new();
        repository.write("docs/other.md", doc);
        repository.write(
            "portal/screenshots/portal-other.json",
            "{\"file\":\"docs/images/portal-other.png\",\"doc\":\"docs/other.md\",\
             \"uncovered\":true}\n",
        );

        let output = repository
            .command(&mut repository.fake(false))
            .expect("the command succeeds");

        assert!(!output.contains("No page shows"), "{doc}: {output}");
        assert_eq!(repository.read("docs/images/portal-other.png"), "committed");
    }
}

#[test]
fn cleanup_keeps_a_picture_that_an_html_tag_shows() {
    for doc in [
        "<img src = \"images/portal-other.png\" alt=\"Portal\">\n",
        "Shown: <img alt=\"Portal\" SRC = images/portal-other.png> here.\n",
        "<picture>\n<source\n  srcset\n  =\n  \"images/portal-none.png 1x, images/portal-other.png 2x\">\n\
         </picture>\n",
    ] {
        let repository = Repository::new();
        repository.write("docs/other.md", doc);
        let record = "portal/screenshots/portal-other.json";
        repository.write(
            record,
            "{\"file\":\"docs/images/portal-other.png\",\"doc\":\"docs/other.md\",\
             \"uncovered\":true}\n",
        );

        let output = repository
            .command(&mut repository.fake(false))
            .expect("the command succeeds");

        assert!(!output.contains("No page shows"), "{doc}: {output}");
        assert_eq!(repository.read("docs/images/portal-other.png"), "committed");
        assert!(repository.root().join(record).is_file(), "{doc}");
    }
}

#[test]
fn cleanup_keeps_a_picture_that_a_srcset_url_with_a_comma_shows() {
    for set in [
        "images/portal-a,b.png 2x",
        " , images/portal-none.png (1, 2) 1x,images/portal-a,b.png",
        "images/portal-a,b.png, images/portal-none.png 2x",
    ] {
        let repository = Repository::new();
        let picture = "docs/images/portal-a,b.png";
        repository.write(picture, "committed");
        repository.write("docs/other.md", &format!("<img srcset=\"{set}\">\n"));
        let record = "portal/screenshots/portal-a,b.json";
        repository.write(
            record,
            &format!("{{\"file\":\"{picture}\",\"doc\":\"docs/other.md\",\"uncovered\":true}}\n"),
        );

        let output = repository
            .command(&mut repository.fake(false))
            .expect("the command succeeds");

        assert!(!output.contains("No page shows"), "{set}: {output}");
        assert_eq!(repository.read(picture), "committed");
        assert!(repository.root().join(record).is_file(), "{set}");
    }
}

#[test]
fn cleanup_reads_an_html_block_that_ends_in_a_multibyte_character() {
    let repository = Repository::new();
    repository.write(
        "docs/other.md",
        "<img src=\"images/portal-other.png\">\ncafé",
    );
    repository.write(
        "portal/screenshots/portal-other.json",
        "{\"file\":\"docs/images/portal-other.png\",\"doc\":\"docs/other.md\",\
         \"uncovered\":true}\n",
    );

    repository
        .command(&mut repository.fake(false))
        .expect("the command succeeds");

    assert_eq!(repository.read("docs/images/portal-other.png"), "committed");
}

#[test]
fn cleanup_keeps_a_picture_that_only_an_html_link_names() {
    for doc in [
        "<a href=\"images/portal-other.png\">Open screenshot</a>\n",
        "See <a\n  HREF = images/portal-other.png>the screenshot</a>.\n",
    ] {
        let repository = Repository::new();
        repository.write("docs/other.md", doc);
        let record = "portal/screenshots/portal-other.json";
        repository.write(
            record,
            "{\"file\":\"docs/images/portal-other.png\",\"doc\":\"docs/other.md\",\
             \"uncovered\":true}\n",
        );

        let output = repository
            .command(&mut repository.fake(false))
            .expect("the command succeeds");

        assert!(!output.contains("No page shows"), "{doc}: {output}");
        assert_eq!(repository.read("docs/images/portal-other.png"), "committed");
        assert!(repository.root().join(record).is_file(), "{doc}");
    }
}

/// Makes deleting `path` fail until the returned value is dropped.
#[cfg(windows)]
fn undeletable(path: &Path) -> Box<dyn std::any::Any> {
    use std::os::windows::fs::OpenOptionsExt;
    // Other readers and writers may open the file, but nothing may delete it.
    let file = fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(path)
        .expect("the file opens");
    Box::new(file)
}

#[cfg(unix)]
fn undeletable(path: &Path) -> Box<dyn std::any::Any> {
    use std::os::unix::fs::PermissionsExt;

    struct Locked(PathBuf);
    impl Drop for Locked {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
    }

    let folder = path.parent().expect("a folder").to_owned();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).expect("the folder locks");
    Box::new(Locked(folder))
}

#[test]
fn a_failed_delete_keeps_the_pictures_deleted_before_it() {
    let repository = Repository::new();
    let later = "docs/services/x/images/a.png";
    repository.write(later, "committed");
    repository.write("docs/service.md", "![A](services/x/images/a.png)\n");
    repository.write(
        "portal/screenshots/x--a.json",
        &format!(
            "{{\"file\":\"{later}\",\"doc\":\"docs/service.md\",\"page\":\"management.html\",\
             \"script\":\"portal/scripts/shots.mjs\"}}\n"
        ),
    );
    repository.git(&["add", "--all"]);
    repository.write(PICTURE, "local edit");
    let mut fake = repository.fake(false);

    let locked = undeletable(&repository.root().join(later));
    let error = command(repository.root(), true, &mut fake, &mut Vec::new())
        .expect_err("the later picture can't be deleted")
        .to_string();
    drop(locked);

    assert!(error.contains("can't delete"), "{error}");
    assert!(fake.ran.is_empty(), "{:?}", fake.ran);
    assert_eq!(repository.read(PICTURE), "local edit");
    assert_eq!(repository.read(later), "committed");
}

/// Commits a data file and the record, with or without its fingerprint, then changes only the
/// record's `inputs` to name that file.
fn name_another_input(recorded: bool) -> Repository {
    let repository = Repository::new();
    repository.write("portal/data.json", "{}\n");
    let mut files = Files::new(repository.root(), Source::Tree).expect("the files are listed");
    let mut record = files.records().expect("the records are read")[RECORD].clone();
    if !recorded {
        record.fingerprint = None;
    }
    repository.write(RECORD, &record.render().expect("the record is written"));
    repository.git(&["add", "--all"]);
    repository.git(&["commit", "--quiet", "--message", "Data"]);
    repository.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    record.inputs = vec!["portal/data.json".to_owned()];
    repository.write(RECORD, &record.render().expect("the record is written"));
    repository
}

#[test]
fn the_command_takes_a_picture_when_only_its_record_names_other_inputs() {
    for recorded in [false, true] {
        let repository = name_another_input(recorded);

        let taken = repository
            .command(&mut repository.fake(false))
            .expect("the command succeeds");

        assert!(
            taken.contains(&format!("Wrote {PICTURE}")),
            "{recorded}: {taken}"
        );
    }
}

#[test]
fn the_hook_lists_a_picture_when_only_its_record_names_other_inputs() {
    for recorded in [false, true] {
        let repository = name_another_input(recorded);
        repository.git(&["add", RECORD]);

        let output = repository.hook();

        assert!(output.contains(PICTURE), "{recorded}: {output}");
    }
}

#[test]
fn the_hook_keeps_a_picture_and_a_record_with_unstaged_edits() {
    for edited in [PICTURE, RECORD] {
        let repository = Repository::new();
        repository.write(PAGE_SCRIPT, "draw(2);\n");
        repository.git(&["add", PAGE_SCRIPT]);
        let local = if edited == PICTURE {
            "edited locally".to_owned()
        } else {
            format!("{}\n", repository.read(RECORD))
        };
        repository.write(edited, &local);
        let index = repository.git(&["ls-files", "--stage", PICTURE, RECORD]);

        let output = repository.hook();

        assert!(output.contains(PICTURE), "{output}");
        assert_eq!(repository.read(edited), local);
        assert_eq!(
            repository.git(&["ls-files", "--stage", PICTURE, RECORD]),
            index
        );
    }
}

#[test]
fn stale_reports_a_record_that_has_no_fingerprint() {
    let repository = Repository::new();
    let mut files = Files::new(repository.root(), Source::Tree).expect("the files are listed");
    let mut record = files.records().expect("the records are read")[RECORD].clone();
    record.fingerprint = None;
    repository.write(RECORD, &record.render().expect("the record is written"));
    let mut out = Vec::new();

    stale(repository.root(), false, &mut out).expect("stale succeeds");

    let out = String::from_utf8(out).expect("UTF-8");
    assert!(
        out.contains(&format!("No recorded fingerprint: {PICTURE}")),
        "{out}"
    );
}

#[cfg(unix)]
#[test]
fn the_command_refuses_pictures_from_a_script_that_started_no_azure_double() {
    let repository = Repository::new();
    let mut host = Host::new(repository.root());
    // A shell stands in for Node, so this drives the real way a script is run and checked.
    host.node = "sh".into();
    host.executable = repository.root().join("azure-double");
    let script = "portal/scripts/shots.mjs";
    repository.write(script, "true\n");

    let error = host
        .run(script)
        .expect_err("nothing was started")
        .to_string();

    assert!(error.contains("didn't start"), "{error}");

    repository.write(
        script,
        "echo \"$AZURE_DOUBLE\" >> \"$AZURE_DOUBLE_STARTS\"\n",
    );
    host.run(script).expect("the launcher started it");
}

#[test]
fn the_container_takes_the_script_as_an_argument_and_not_as_shell_source() {
    let script = "portal/scripts/$(touch owned); exit.mjs";

    let args = run_args("run", "name", "image", script);

    assert_eq!(args.last().unwrap(), "./scripts/$(touch owned); exit.mjs");
    let others = &args[..args.len() - 1];
    assert!(
        others.iter().all(|arg| !arg.contains("owned")),
        "{others:?}"
    );
    assert!(others.iter().any(|arg| arg.contains("node \"$1\"")));
}

#[test]
fn two_container_runs_share_no_name_and_remove_only_their_own() {
    let (first, second) = (Run::start().unwrap(), Run::start().unwrap());
    let names = |run: &Run| {
        [
            run.reserve_image("portal").unwrap(),
            run.reserve_container("script-1").unwrap(),
        ]
    };
    let scratch = first.directory("copy-1").unwrap();
    let kept = second.directory("copy-1").unwrap();
    for (mine, theirs) in names(&first).iter().zip(names(&second)) {
        assert_ne!(*mine, theirs);
    }
    assert_ne!(scratch, kept);

    // The reserved engine resources were never made, so only removal of scratch is observed.
    let only_directory = Run::start().unwrap();
    let own = only_directory.directory("copy-1").unwrap();
    only_directory.cleanup().unwrap();

    assert!(!own.exists());
    assert!(scratch.exists() && kept.exists());
    for directory in [scratch, kept] {
        fs::remove_dir(directory).unwrap();
    }
}

#[test]
fn a_script_that_writes_no_picture_leaves_the_old_one() {
    struct Silent;
    impl Generator for Silent {
        fn prepare(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn run(&mut self, _script: &str) -> Result<(), Box<dyn Error>> {
            Ok(())
        }
    }
    let repository = Repository::new();
    let mut out = Vec::new();

    let error = command(repository.root(), true, &mut Silent, &mut out)
        .expect_err("the picture is missing");

    assert!(error.to_string().contains("didn't write"), "{error}");
    assert_eq!(repository.read(PICTURE), "committed");
}

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;

use super::records::Record;
use super::{RECORD_WRITE, RecordWrite};

const OTHER_PICTURE: &str = "docs/images/portal-other.png";
const OTHER_RECORD: &str = "portal/screenshots/portal-other.json";
const INJECTED: &str = "injected failure of the second record write";
const SNAPSHOT: [&str; 4] = [RECORD, OTHER_RECORD, PICTURE, OTHER_PICTURE];

/// A repository with two taken pictures from one script. Each record holds a stale fingerprint in
/// hand-spaced JSON, and each picture holds its own local bytes; `PICTURE` is absent unless
/// `overview` is set. Returns the fingerprint that a capture records for each record.
fn two_records(overview: bool) -> (Repository, BTreeMap<String, String>) {
    let repository = Repository::new();
    for (record, picture, doc) in [
        (RECORD, PICTURE, "docs/portal.md"),
        (OTHER_RECORD, OTHER_PICTURE, "docs/other.md"),
    ] {
        repository.write(
            record,
            &format!(
                "{{ \"file\" : \"{picture}\",  \"doc\" : \"{doc}\", \
                 \"page\" : \"management.html\", \"script\" : \"portal/scripts/shots.mjs\", \
                 \"fingerprint\" : \"stale\" }}\n"
            ),
        );
    }
    repository.write(PICTURE, "local overview");
    repository.write(OTHER_PICTURE, "local other");
    if !overview {
        fs::remove_file(repository.root().join(PICTURE)).expect("the picture is removed");
    }
    let mut files = Files::new(repository.root(), Source::Tree).expect("the files are listed");
    let mut fingerprints = BTreeMap::new();
    for (path, record) in files.records().expect("the records are read") {
        let fingerprint = files.fingerprint(&record).expect("a fingerprint");
        fingerprints.insert(path, fingerprint);
    }
    assert_eq!(
        fingerprints.keys().collect::<Vec<_>>(),
        [OTHER_RECORD, RECORD],
        "the fixture has both records"
    );
    (repository, fingerprints)
}

/// The exact bytes of both records and both pictures, or `None` for a missing file.
fn snapshot(root: &Path) -> BTreeMap<&'static str, Option<Vec<u8>>> {
    SNAPSHOT
        .iter()
        .map(|&path| (path, fs::read(root.join(path)).ok()))
        .collect()
}

/// The fingerprint that the record on disk holds.
fn recorded(root: &Path, record: &str) -> Option<String> {
    let bytes = fs::read(root.join(record)).ok()?;
    serde_json::from_slice::<Record>(&bytes).ok()?.fingerprint
}

/// What the files held when a record write began.
#[derive(Debug)]
struct Seen {
    record: PathBuf,
    pictures: [Option<Vec<u8>>; 2],
    other_fingerprint: Option<String>,
}

/// Removes the record-write hook, even when the test fails.
struct Injected;

impl Drop for Injected {
    fn drop(&mut self) {
        RECORD_WRITE.with(|hook| *hook.borrow_mut() = None);
    }
}

/// Lets every record write happen except the second, which fails once without touching the file.
/// Each write first notes what the files held.
fn fail_second_record_write(root: &Path) -> (Injected, Rc<RefCell<Vec<Seen>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    let root = root.to_owned();
    let write: RecordWrite = Box::new(move |path: &Path| {
        let mut log = log.borrow_mut();
        log.push(Seen {
            record: path.to_owned(),
            pictures: [
                fs::read(root.join(PICTURE)).ok(),
                fs::read(root.join(OTHER_PICTURE)).ok(),
            ],
            other_fingerprint: recorded(&root, OTHER_RECORD),
        });
        (log.len() == 2).then(|| Err(io::Error::other(INJECTED)))
    });
    RECORD_WRITE.with(|hook| *hook.borrow_mut() = Some(write));
    (Injected, seen)
}

#[test]
fn a_failed_record_write_restores_selected_files() {
    for overview in [true, false] {
        let (repository, fingerprints) = two_records(overview);
        let root = repository.root();
        let before = snapshot(root);
        let mut fake = repository.fake(false);
        let mut out = Vec::new();

        let (injected, seen) = fail_second_record_write(root);
        let error = command(root, true, &mut fake, &mut out)
            .expect_err("the second record write fails")
            .to_string();
        drop(injected);

        let out = String::from_utf8(out).expect("UTF-8");
        assert!(error.contains(INJECTED), "overview {overview}: {error}");
        assert!(!out.contains("Wrote"), "overview {overview}: {out}");
        assert_eq!(
            fake.ran,
            ["portal/scripts/shots.mjs"],
            "overview {overview}"
        );
        let seen = seen.borrow();
        assert!(seen.len() >= 2, "overview {overview}: {seen:?}");
        let retaken = Some(b"retaken".to_vec());
        assert_eq!(
            seen[0].record,
            root.join(OTHER_RECORD),
            "overview {overview}"
        );
        assert_eq!(
            seen[0].other_fingerprint.as_deref(),
            Some("stale"),
            "overview {overview}"
        );
        assert_eq!(seen[1].record, root.join(RECORD), "overview {overview}");
        assert_eq!(
            seen[1].pictures,
            [retaken.clone(), retaken],
            "overview {overview}: both captures succeeded before the failure"
        );
        assert_eq!(
            seen[1].other_fingerprint.as_ref(),
            Some(&fingerprints[OTHER_RECORD]),
            "overview {overview}: the first record was written before the failure"
        );
        assert_eq!(
            snapshot(root),
            before,
            "rollback snapshot must match after the late write failure"
        );
    }
}

#[test]
fn successful_record_writes_keep_selected_captures() {
    let (repository, fingerprints) = two_records(true);
    let root = repository.root();
    let mut fake = repository.fake(false);
    let mut out = Vec::new();

    command(root, true, &mut fake, &mut out).expect("both pictures are taken");

    let out = String::from_utf8(out).expect("UTF-8");
    assert_eq!(repository.read(PICTURE), "retaken");
    assert_eq!(repository.read(OTHER_PICTURE), "retaken");
    for (record, fingerprint) in &fingerprints {
        assert_eq!(
            recorded(root, record).as_ref(),
            Some(fingerprint),
            "{record}"
        );
    }
    for picture in [PICTURE, OTHER_PICTURE] {
        let wrote = format!("Wrote {picture}");
        assert_eq!(
            out.lines().filter(|line| *line == wrote).count(),
            1,
            "{out}"
        );
    }
    assert_eq!(
        out.lines()
            .filter(|line| line.starts_with("Wrote "))
            .count(),
        2,
        "{out}"
    );
}

#[cfg(target_os = "linux")]
fn assert_missing_picture(path: &Path) {
    assert_eq!(
        fs::read(path).map_err(|error| error.kind()),
        Err(io::ErrorKind::NotFound),
        "{}",
        path.display()
    );
}

#[cfg(target_os = "linux")]
fn read_selected_records(root: &Path) -> [Vec<u8>; 2] {
    [OTHER_RECORD, RECORD].map(|path| fs::read(root.join(path)).expect("the record is readable"))
}

#[cfg(target_os = "linux")]
fn before_capture(root: &Path) -> ([Vec<u8>; 2], Vec<u8>) {
    let other = root.join(OTHER_PICTURE);
    fs::remove_file(&other).expect("the other picture is removed");
    assert_missing_picture(&other);
    (
        read_selected_records(root),
        fs::read(root.join(PICTURE)).expect("the local overview is readable"),
    )
}

#[cfg(target_os = "linux")]
fn assert_second_record_attempt(root: &Path, seen: &[Seen], fresh: &str) {
    let [first, second, ..] = seen else {
        panic!("expected two record write attempts: {seen:?}");
    };
    assert_eq!(first.record, root.join(OTHER_RECORD));
    assert_eq!(first.other_fingerprint.as_deref(), Some("stale"));
    assert_eq!(second.record, root.join(RECORD));
    assert_eq!(second.other_fingerprint.as_deref(), Some(fresh));
    let retaken = Some(b"retaken".to_vec());
    assert_eq!(second.pictures, [retaken.clone(), retaken]);
}

#[cfg(target_os = "linux")]
fn assert_no_wrote(out: &[u8]) {
    let out = std::str::from_utf8(out).expect("UTF-8");
    assert!(!out.contains("Wrote"), "{out}");
}

#[cfg(target_os = "linux")]
#[test]
fn record_rollback_restores_later_picture_after_delete_fails() {
    struct ProtectOther {
        fake: Fake,
        guard: Option<Box<dyn std::any::Any>>,
    }

    impl Generator for ProtectOther {
        fn prepare(&mut self) -> Result<(), String> {
            self.fake.prepare()
        }

        fn run(&mut self, script: &str) -> Result<(), Box<dyn Error>> {
            self.fake.run(script)?;
            let other = self.fake.root.join(OTHER_PICTURE);
            self.guard = Some(undeletable(&other));
            assert_eq!(
                fs::remove_file(&other)
                    .expect_err("the regenerated other picture cannot be unlinked")
                    .kind(),
                io::ErrorKind::PermissionDenied
            );
            assert_eq!(
                fs::read(other)
                    .expect("the other picture is readable")
                    .as_slice(),
                b"retaken"
            );
            Ok(())
        }
    }

    let (repository, fingerprints) = two_records(true);
    let root = repository.root();
    let (records, overview) = before_capture(root);
    let mut generator = ProtectOther {
        fake: repository.fake(false),
        guard: None,
    };
    let mut out = Vec::new();
    let (_injected, seen) = fail_second_record_write(root);

    let error = command(root, true, &mut generator, &mut out)
        .expect_err("the second record write fails")
        .to_string();
    drop(generator.guard.take());

    assert_eq!(generator.fake.ran, ["portal/scripts/shots.mjs"]);
    assert_second_record_attempt(root, &seen.borrow(), &fingerprints[OTHER_RECORD]);
    let (write, rollback) = error.split_once('\n').expect("a rollback diagnostic");
    assert_eq!(write, format!("can't write {RECORD}: {INJECTED}"));
    let delete = format!("can't delete {}: ", root.join(OTHER_PICTURE).display());
    assert!(
        rollback.lines().any(|line| line.starts_with(&delete)),
        "{error}"
    );
    assert_no_wrote(&out);
    assert_eq!(read_selected_records(root), records);
    assert_eq!(repository.read(OTHER_PICTURE), "retaken");
    assert_eq!(
        fs::read(root.join(PICTURE)).expect("the overview is restored"),
        overview
    );
}

#[cfg(target_os = "linux")]
struct ImageDirectoryPermissions {
    directory: PathBuf,
    original: fs::Permissions,
}

#[cfg(target_os = "linux")]
impl Drop for ImageDirectoryPermissions {
    fn drop(&mut self) {
        fs::set_permissions(&self.directory, self.original.clone())
            .expect("the original image directory permissions are restored");
    }
}

#[cfg(target_os = "linux")]
fn unlistable_images(root: &Path, overview: &[u8]) -> ImageDirectoryPermissions {
    use std::os::unix::fs::PermissionsExt;

    let directory = root.join("docs/images");
    let original = fs::metadata(&directory)
        .expect("image directory metadata")
        .permissions();
    let guard = ImageDirectoryPermissions {
        directory,
        original,
    };
    fs::set_permissions(&guard.directory, fs::Permissions::from_mode(0o300))
        .expect("the image directory is writable and searchable only");
    assert_eq!(
        fs::read_dir(&guard.directory)
            .expect_err("the image directory cannot be listed")
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    let picture = root.join(PICTURE);
    assert_eq!(
        fs::read(&picture).expect("the overview is readable by name"),
        overview
    );
    fs::remove_file(&picture).expect("the overview can be unlinked");
    assert_missing_picture(&picture);
    fs::File::create_new(&picture).expect("the overview can be recreated");
    fs::write(&picture, overview).expect("the overview can be overwritten");
    guard
}

#[cfg(target_os = "linux")]
#[test]
fn capture_failure_uses_only_enumerated_picture_snapshot() {
    let (repository, _) = two_records(true);
    let root = repository.root();
    let (records, overview) = before_capture(root);
    let _permissions = unlistable_images(root, &overview);
    let mut fake = repository.fake(false);
    fake.fails = true;
    let mut out = Vec::new();
    let (_injected, seen) = fail_second_record_write(root);

    let error = command(root, true, &mut fake, &mut out).expect_err("the capture fails");

    assert_eq!(fake.ran, ["portal/scripts/shots.mjs"]);
    assert_eq!(error.to_string(), "the capture failed");
    assert!(seen.borrow().is_empty(), "{seen:?}");
    assert_no_wrote(&out);
    assert_eq!(read_selected_records(root), records);
    assert_missing_picture(&root.join(OTHER_PICTURE));
    assert_missing_picture(&root.join(PICTURE));
}

#[cfg(target_os = "linux")]
#[test]
fn record_rollback_restores_picture_in_unlistable_directory() {
    let (repository, fingerprints) = two_records(true);
    let root = repository.root();
    let (records, overview) = before_capture(root);
    let _permissions = unlistable_images(root, &overview);
    let mut fake = repository.fake(false);
    let mut out = Vec::new();
    let (_injected, seen) = fail_second_record_write(root);

    let error =
        command(root, true, &mut fake, &mut out).expect_err("the second record write fails");

    assert_eq!(fake.ran, ["portal/scripts/shots.mjs"]);
    assert_second_record_attempt(root, &seen.borrow(), &fingerprints[OTHER_RECORD]);
    assert_eq!(
        error.to_string(),
        format!("can't write {RECORD}: {INJECTED}")
    );
    assert_no_wrote(&out);
    assert_eq!(read_selected_records(root), records);
    assert_eq!(
        fs::read(root.join(PICTURE)).expect("the overview is restored"),
        overview
    );
    assert_missing_picture(&root.join(OTHER_PICTURE));
}
