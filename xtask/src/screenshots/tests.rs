use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use super::generate::Generator;
use super::records::{Files, Source, git};
use super::{command, hook};
use crate::scratch::Scratch;

const PICTURE: &str = "docs/images/portal-overview.png";
const RECORD: &str = "portal/screenshots/portal-overview.json";
const PAGE_SCRIPT: &str = "portal/pages/management.js";

/// A generator that writes `picture` for every script, or one that's missing a browser.
#[derive(Default)]
struct Fake {
    root: PathBuf,
    missing: bool,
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
            ran: Vec::new(),
        }
    }

    fn hook(&self, fake: &mut Fake) -> String {
        let mut out = Vec::new();
        hook(self.root(), fake, &mut out).expect("the hook succeeds");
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
fn the_hook_retakes_and_stages_only_the_affected_picture() {
    let repository = Repository::new();
    let before = repository.read(RECORD);
    repository.write(PAGE_SCRIPT, "draw(2);\n");
    repository.git(&["add", PAGE_SCRIPT]);

    let mut fake = repository.fake(false);
    let output = repository.hook(&mut fake);

    assert!(output.contains("retook and staged"), "{output}");
    assert_eq!(fake.ran, ["portal/scripts/shots.mjs"]);
    assert_eq!(repository.read(PICTURE), "retaken");
    assert_eq!(repository.read("docs/images/portal-other.png"), "committed");
    assert_ne!(repository.read(RECORD), before);
    let staged = repository.staged();
    assert!(staged.contains(PICTURE), "{staged}");
    assert!(staged.contains(RECORD), "{staged}");
}

#[test]
fn the_hook_lists_the_picture_once_when_it_cannot_take_it() {
    let repository = Repository::new();
    repository.write(PAGE_SCRIPT, "draw(2);\n");
    repository.git(&["add", PAGE_SCRIPT]);

    let first = repository.hook(&mut repository.fake(true));
    let again = repository.hook(&mut repository.fake(true));
    repository.write(PAGE_SCRIPT, "draw(3);\n");
    repository.git(&["add", PAGE_SCRIPT]);
    let changed = repository.hook(&mut repository.fake(true));

    assert!(first.contains(PICTURE), "{first}");
    assert!(first.contains("no browser"), "{first}");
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
    let mut fake = repository.fake(false);
    assert_eq!(repository.hook(&mut fake), "");

    repository.write(PAGE_SCRIPT, "draw(2);\n");
    repository.git(&["add", PAGE_SCRIPT]);
    repository.git(&["commit", "--quiet", "--message", "Stale"]);
    repository.write("notes.txt", "unrelated\n");
    repository.git(&["add", "notes.txt"]);
    assert_eq!(repository.hook(&mut fake), "");
    assert_eq!(fake.ran, Vec::<String>::new());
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
            "doesn't start azure-double",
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
