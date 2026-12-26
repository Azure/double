//! The runner finds each program a run starts the way the platform does. `revalidate` records
//! the file it found for each step's check and then runs it, so these tests read the lookup
//! from the record.
use crate::{
    executable_copy::copy_executable,
    support::{BUILD, Scratch, text},
};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// Three agent steps whose checks name the same program three ways: with a folder part, as an
/// absolute path, and as a bare name.
const SPELLED: &str = r#"
name: flow
inputs: [scope]
required_checks: [scenarios]
start: near
steps:
  - id: near
    kind: agent
    agent: Rowan
    inputs: [scope]
    output_schema: result.schema.json
    validation: [./tools/judge, judge, build.json, "{output}"]
    transitions: { success: fixed, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: fixed
    kind: agent
    agent: Rowan
    inputs: [scope]
    output_schema: result.schema.json
    validation: ['ABSOLUTE', judge, build.json, "{output}"]
    transitions: { success: named, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: named
    kind: agent
    agent: Rowan
    inputs: [scope]
    output_schema: result.schema.json
    validation: [judge, judge, build.json, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// The check program's file name on this platform.
fn judge() -> String {
    format!("judge{}", env::consts::EXE_SUFFIX)
}

/// Copies this test binary into `dir` as the check program `judge`, and returns the copy.
fn place(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let copy = dir.join(judge());
    copy_executable(&env::current_exe().unwrap(), &copy);
    copy
}

/// A run of the spelled flow, completed with `--workdir` set to `site`, a folder that isn't the
/// runner's current directory.
struct Spelled {
    scratch: Scratch,
    site: PathBuf,
    /// The program the `fixed` step names by its absolute path.
    fixed: PathBuf,
    /// The folder on the search path where the `named` step's program was found.
    path: PathBuf,
}

impl Spelled {
    fn completed(run: &str) -> Self {
        let scratch = Scratch::new(run);
        let site = scratch.root.join("site");
        let near = place(&site.join("tools"));
        fs::write(site.join("build.json"), BUILD).unwrap();
        // The same spelling from the runner's current directory finds a copy that rejects.
        let decoy = place(&scratch.work.join("tools"));
        fs::write(decoy.with_file_name("reject"), "build.json").unwrap();
        let fixed = place(&scratch.root.join("fixed"));
        let path = scratch.root.join("path");
        place(&path);
        scratch.use_checks(&path);
        let flow = SPELLED.replace("ABSOLUTE", fixed.to_str().unwrap());
        fs::write(scratch.work.join("flow.yaml"), flow).unwrap();
        let answer = json!([{ "output": BUILD, "spent": 1 }]);
        scratch.answers(&json!({ "near": answer, "fixed": answer, "named": answer }));
        let workdir = site.to_str().unwrap();
        let start = [
            "--workflow",
            "flow.yaml",
            "--budget",
            "5",
            "--input",
            "scope=scope.txt",
            "--workdir",
            workdir,
        ];
        let out = scratch.launch(run, &start);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(near.exists());
        Self {
            scratch,
            site,
            fixed,
            path,
        }
    }

    /// Checks every step again and returns the file the runner found for each step's check.
    fn found(&self, run: &str) -> Vec<(String, PathBuf)> {
        let out = self.scratch.invoke(run, "revalidate", &[]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
        printed["revalidate"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|step| {
                let path = step["check"]["path"].as_str().unwrap();
                (step["step"].as_str().unwrap().to_owned(), path.into())
            })
            .collect()
    }

    /// The file found for the `named` step's check.
    fn named(&self, run: &str) -> PathBuf {
        let found = self.found(run);
        let (step, path) = found.last().unwrap();
        assert_eq!(step, "named");
        path.clone()
    }
}

fn pair(step: &str, path: PathBuf) -> (String, PathBuf) {
    (step.to_owned(), path)
}

/// A program with a folder part is found from `--workdir`, not the runner's current directory.
/// An absolute path is used as given. A bare name is found on the search path. On Windows the
/// first and last are spelled without `.exe` and found with it.
pub(crate) fn each_spelling_of_a_program_finds_its_file() {
    let run = Spelled::completed("lookup-spelled");
    let tools = run.site.join("tools").join(judge());
    assert_eq!(
        run.found("lookup-spelled"),
        [
            pair("near", tools),
            pair("fixed", run.fixed.clone()),
            pair("named", run.path.join(judge())),
        ]
    );
}

/// On Linux and macOS a relative search path entry, and an empty one, start from `--workdir`.
#[cfg(unix)]
pub(crate) fn relative_and_empty_path_entries_start_from_the_workdir() {
    let run = Spelled::completed("lookup-relative");
    place(&run.site.join("bin"));
    run.scratch.search_only(&[Path::new("bin")]);
    assert_eq!(
        run.named("lookup-relative"),
        run.site.join("bin").join("judge")
    );

    place(&run.site);
    let empty = run.scratch.root.join("empty");
    fs::create_dir_all(&empty).unwrap();
    run.scratch.search_only(&[&empty, Path::new("")]);
    assert_eq!(run.named("lookup-relative"), run.site.join("judge"));
}

/// On Linux and macOS a file without permission to execute is passed over for a later entry.
#[cfg(unix)]
pub(crate) fn path_entry_without_an_executable_file_is_skipped() {
    use std::os::unix::fs::PermissionsExt as _;
    let run = Spelled::completed("lookup-mode");
    let (plain, runnable) = (run.scratch.root.join("plain"), run.scratch.root.join("x"));
    let copy = place(&plain);
    fs::set_permissions(&copy, fs::Permissions::from_mode(0o644)).unwrap();
    place(&runnable);
    run.scratch.search_only(&[&plain, &runnable]);
    assert_eq!(run.named("lookup-mode"), runnable.join("judge"));
}

/// On Windows a program beside `runner.exe` comes before one on the search path.
#[cfg(windows)]
pub(crate) fn program_beside_the_runner_comes_before_path() {
    let run = Spelled::completed("lookup-beside");
    let bin = run.scratch.root.join("bin");
    let beside = place(&bin);
    let runner = bin.join("runner.exe");
    fs::copy(env!("CARGO_BIN_EXE_runner"), &runner).unwrap();
    run.scratch.use_runner(&runner);
    assert_eq!(run.named("lookup-beside"), beside);
}

/// One agent step checked by `fc`, which compares two files and is in the Windows system folder.
#[cfg(windows)]
const SYSTEM: &str = r#"
name: flow
inputs: [scope]
required_checks: [scenarios]
start: named
steps:
  - id: named
    kind: agent
    agent: Rowan
    inputs: [scope]
    output_schema: result.schema.json
    validation: [fc, /b, build.json, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// On Windows the system folders come before the search path: a copy of the test binary named
/// `fc.exe` first on the path isn't the file found.
#[cfg(windows)]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub(crate) fn system_folders_come_before_path() {
    let scratch = Scratch::new("lookup-system");
    fs::write(scratch.work.join("flow.yaml"), SYSTEM).unwrap();
    scratch.answers(&json!({ "named": [{ "output": BUILD, "spent": 1 }] }));
    let path = scratch.root.join("path");
    fs::create_dir_all(&path).unwrap();
    fs::copy(env::current_exe().unwrap(), path.join("fc.exe")).unwrap();
    scratch.use_checks(&path);
    let out = scratch.start("lookup-system", "5");
    assert!(out.status.success(), "{}", text(&out.stderr));

    let out = scratch.invoke("lookup-system", "revalidate", &[]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    let root = PathBuf::from(env::var_os("SystemRoot").unwrap());
    let system = root.join("System32").join("fc.exe");
    assert_eq!(
        printed["revalidate"]["steps"][0]["check"]["path"],
        json!(system.to_str().unwrap())
    );
}
