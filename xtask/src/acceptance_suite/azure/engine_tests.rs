//! Runs the test program's container with a script in the program's place, and checks what the
//! container engine keeps of its output. The script writes a synthetic exchange and needs no Azure.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};
use std::thread;
use std::time::Duration;

use super::{ENGINE, Program, Results, Rules, results, test_command};

/// A program in the test image, which the script stands in for.
const PROGRAM: Program = Program::Python {
    folder: ".",
    script: "run.py",
};

/// The key in the synthetic exchange. The script writes it in two parts, so only the script's
/// output holds it whole.
const KEY: &str = "synthetic-exchange-key";

/// Prints a line, writes an exchange to the results file, and ends when the file `go` appears. A
/// program that is interrupted before then leaves the results without their end.
const SCRIPT: &str = r#"#!/bin/sh
echo "a printed line"
printf '{"started": "now", "versions": {}, "cases": [{"id": "first", "outcome": "passed", "detail": "", "tests": [], "responses": [], "exchanges": [{"request": {"method": "GET", "target": "/", "length": 0, "body": "", "headers": {}}, "response": {"status": 200, "headers": {}, "length": 22, "body": "%s-key"}}]}' synthetic-exchange > "$3"
touch /tmp/written
while ! test -e /acceptance/go; do sleep 0.1; done
printf ']}' > "$3"
"#;

/// A folder with the script where the program's interpreter would be, removed when dropped.
struct Built(PathBuf);

impl Built {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test needs a folder that the container engine can mount"
    )]
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("xtask-azure-engine-{name}-{}", process::id()));
        let folder = Self(folder);
        let bin = folder.0.join("venv/bin");
        fs::create_dir_all(&bin).expect("a folder");
        let python = bin.join("python");
        fs::write(&python, SCRIPT).expect("the script");
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).expect("an executable");
        folder
    }

    /// The IDs of the containers that mount the folder, also stopped ones.
    fn containers(&self) -> Vec<String> {
        let listed = podman(&["ps", "--all", "--quiet", "--filter", "volume=/acceptance"]);
        assert!(listed.status.success(), "{listed:?}");
        let source = "{{range .Mounts}}{{.Source}}{{end}}";
        text(&listed)
            .split_whitespace()
            .filter(|id| {
                let mounted = podman(&["inspect", "--format", source, id]);
                Path::new(text(&mounted).trim()) == self.0
            })
            .map(str::to_owned)
            .collect()
    }

    fn remove_containers(&self) {
        for id in self.containers() {
            podman(&["rm", "--force", "--time", "0", &id]);
        }
    }

    /// The ID of the container, once the script has written the exchange.
    fn written(&self) -> String {
        for _ in 0..600 {
            if let [id] = self.containers().as_slice()
                && podman(&["exec", id, "test", "-e", "/tmp/written"])
                    .status
                    .success()
            {
                return id.clone();
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("the script wrote no exchange");
    }
}

impl Drop for Built {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Removes the folder's containers when dropped, so a check that fails while a container runs also
/// ends the thread that waits for it.
struct End<'a>(&'a Built);

impl Drop for End<'_> {
    fn drop(&mut self) {
        self.0.remove_containers();
    }
}

fn podman(args: &[&str]) -> Output {
    Command::new(ENGINE)
        .args(args)
        .output()
        .expect("podman runs")
}

/// What a command printed, on either stream.
fn text(output: &Output) -> String {
    [&output.stdout, &output.stderr]
        .map(|stream| String::from_utf8_lossy(stream).into_owned())
        .concat()
}

/// Every file in `folder`, with its content.
fn files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).expect("a folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push((path.clone(), fs::read(&path).expect("a file")));
        }
    }
    found.sort();
    found
}

/// Runs the container that a run against Azure starts, lets `end` end it after the script wrote
/// the exchange, and returns the results. Neither the container's log and files, while it runs, nor
/// the folder it mounts, afterwards, holds the exchange, and the container is gone.
#[expect(
    clippy::disallowed_methods,
    reason = "the caller chooses the image, as for the other container tests"
)]
fn run(name: &str, end: impl FnOnce(&Built, &str)) -> Result<Results, String> {
    let image = std::env::var("DOUBLE_TEST_IMAGE").expect("the image in DOUBLE_TEST_IMAGE");
    let built = Built::new(name);
    let before = files(&built.0);
    let read = thread::scope(|scope| {
        let running = scope.spawn(|| {
            results(&mut test_command(&built.0, &image, PROGRAM, &[]))
                .map_err(|error| error.to_string())
        });
        let _end = End(&built);
        let id = built.written();
        let log = podman(&["logs", &id]);
        assert!(
            !text(&log).contains(KEY),
            "The engine's log has the exchange."
        );
        let search = "! grep -rlF \"$0-key\" /acceptance /home /root /run /tmp /var";
        let found = podman(&["exec", &id, "sh", "-c", search, "synthetic-exchange"]);
        assert!(
            found.status.success(),
            "A file has the exchange: {}",
            text(&found)
        );
        end(&built, &id);
        running.join().expect("the run's thread")
    });
    assert_eq!(built.containers(), Vec::<String>::new());
    let _ = fs::remove_file(built.0.join("go"));
    assert!(
        files(&built.0) == before,
        "The run changed the mounted folder."
    );
    read
}

fn finish(built: &Built, _: &str) {
    fs::write(built.0.join("go"), "").expect("the file that ends the script");
}

/// The exchange reaches the task through the engine, and a run whose exchange holds the account's
/// key is refused. An interrupted run fails without the exchange in its error.
#[test]
fn a_container_leaves_no_exchange_when_a_run_ends_is_refused_or_is_interrupted() {
    let rules = Rules::parse(include_str!(
        "../../../../tests/acceptance/storage/blob/exchange-rules.json"
    ))
    .expect("rules");

    let mut read = run("finished", finish).expect("results");
    assert_eq!(read.cases[0].exchanges[0]["response"]["body"], KEY);
    read.comparable(Some(&rules), vec!["another-key".to_owned()])
        .expect("no secret");

    let mut read = run("refused", finish).expect("results");
    let refused = read
        .comparable(Some(&rules), vec![KEY.to_owned()])
        .expect_err("a refusal");
    assert!(refused.contains("holds a secret of the run"), "{refused}");
    assert!(!refused.contains(KEY), "{refused}");

    let interrupted = run("interrupted", |_, id| {
        assert!(podman(&["kill", id]).status.success());
    });
    let error = interrupted.err().expect("a failure");
    assert!(error.starts_with("The test program failed with"), "{error}");
    assert!(!error.contains(KEY), "{error}");
}
