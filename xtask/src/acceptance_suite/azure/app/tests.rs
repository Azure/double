use std::fs;
use std::path::PathBuf;
use std::process::Command;

use super::super::{Names, Program, entra};
use super::{create, is_site, script, test};

const APP: &str = "00000000-0000-0000-0000-000000000002";
const PROGRAM: Program = Program::Python {
    folder: "python",
    script: "run.py",
};

fn names() -> Names {
    Names::new(0xab, 0xcd, 0xef)
}

/// A new folder with a suite that has one program.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its scratch directories"
)]
fn suite(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("xtask-app-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("suite/python")).expect("a suite");
    fs::write(folder.join("suite/python/run.py"), "the program\n").expect("a program");
    folder
}

#[test]
fn only_an_apps_own_site_gets_a_management_token() {
    assert!(is_site("https://double.scm.azurewebsites.net/api/vfs/a"));
    for other in [
        "https://example/.scm.azurewebsites.net/",
        "https://double.scm.azurewebsites.net.example/",
        "http://double.scm.azurewebsites.net/",
        "https://double.azurewebsites.net/",
    ] {
        assert!(!is_site(other), "{other}");
    }
}

#[test]
fn the_app_has_an_identity_without_a_role() {
    let mut commands = Vec::new();
    let mut az = |args: &[&str]| {
        let command = args.join(" ");
        let answer = match command.as_str() {
            show if show.starts_with("webapp identity show") => APP,
            rest if rest.starts_with("rest --method get") => "app-client",
            _ => "",
        };
        commands.push(command);
        Ok(answer.to_owned())
    };
    let mut private = entra::Made::default();
    let settings = create(&mut az, &names(), &mut private).expect("an app");
    assert_eq!(
        settings,
        [
            ("MANAGED_IDENTITY_AZURE_APP_OBJECT", APP.to_owned()),
            ("MANAGED_IDENTITY_AZURE_APP_CLIENT", "app-client".to_owned()),
        ]
    );
    let app = commands
        .iter()
        .find(|command| command.starts_with("webapp create"))
        .expect("an app");
    for option in [
        "--assign-identity [system]",
        "--https-only true",
        "--basic-auth Disabled",
    ] {
        assert!(app.contains(option), "{app}");
    }
    assert!(
        !commands.iter().any(|command| command.starts_with("role")),
        "{commands:?}"
    );
    assert_eq!(
        private.hide(&format!("{APP} app-client")),
        "<identity> <identity>"
    );
}

/// The results are there only when the program ends, so the run looks until then.
#[test]
fn a_run_uploads_the_program_and_waits_for_its_results() {
    let folder = suite("upload");
    let own = folder.join("program-0");
    fs::create_dir(&own).expect("the program's folder");
    let mut commands = Vec::new();
    let mut looks = 0;
    let mut az = |args: &[&str]| {
        commands.push(args.join(" "));
        if args[..3] != ["rest", "--method", "get"] {
            return Ok(String::new());
        }
        looks += 1;
        if looks < 3 {
            return Err("Not Found".to_owned());
        }
        Ok("Results: {\"started\":\"now\",\"versions\":{},\"cases\":[]}".to_owned())
    };
    let source = folder.join("suite");
    let results = test(&mut az, &names(), &source, &own, "image", PROGRAM, &[]);
    assert_eq!(results.expect("results").started, "now");
    let site = "https://double00000000000000ab.scm.azurewebsites.net/api/vfs/site";
    assert!(
        commands[0].starts_with(&format!(
            "rest --method put --url {site}/program-0.sh --body @"
        )),
        "{commands:?}"
    );
    assert!(commands[1].contains("--container-image-name image"));
    assert!(commands[2].contains("--startup-file bash /home/site/program-0.sh --always-on true"));
    assert_eq!(
        commands[3..],
        [(); 3].map(|()| format!("rest --method get --url {site}/program-0.txt"))
    );
    fs::remove_dir_all(folder).expect("the folder is removed");
}

#[test]
fn an_app_without_results_is_an_error() {
    let folder = suite("silent");
    let mut looks = 0;
    let mut az = |args: &[&str]| {
        if args[..3] != ["rest", "--method", "get"] {
            return Ok(String::new());
        }
        looks += 1;
        Err("Not Found".to_owned())
    };
    let source = folder.join("suite");
    let error = test(&mut az, &names(), &source, &folder, "image", PROGRAM, &[])
        .err()
        .expect("a failure")
        .to_string();
    assert!(error.ends_with("The last answer: Not Found"), "{error}");
    assert!(looks > 1, "{looks}");
    fs::remove_dir_all(folder).expect("the folder is removed");
}

#[test]
fn an_upload_error_does_not_hold_a_local_path() {
    let folder = suite("path");
    let mut az = |args: &[&str]| Err(format!("az {} failed", args.join(" ")));
    let source = folder.join("suite");
    let error = test(&mut az, &names(), &source, &folder, "image", PROGRAM, &[])
        .err()
        .expect("a failure")
        .to_string();
    assert!(error.contains("--body @app.sh "), "{error}");
    fs::remove_dir_all(folder).expect("the folder is removed");
}

/// A shell on this machine runs the script, with stand-ins for the build, for the listener, and for
/// the wait that keeps the container from ending. App Service stops an app that answers no request,
/// so the listener starts each time the container does.
#[test]
fn the_script_leaves_the_results_or_the_log_in_the_apps_folder() {
    for (status, wrote, expected) in [
        ("0", "yes", "Results: {\"cases\":[]}\n"),
        ("0", "no", "noise\nThe program wrote no results.\n"),
        ("1", "yes", "noise\n"),
        (
            "124",
            "no",
            "noise\nThe program ran longer than 1800 seconds.\n",
        ),
    ] {
        let folder = suite(&format!("script-{status}-{wrote}"));
        let root = folder.join("root");
        fs::create_dir_all(root.join("home/site")).expect("the app's folder");
        let settings = [("NAME", "it's a value".to_owned())];
        let text = script(
            root.to_str().expect("a path"),
            "program-0.txt",
            &folder.join("suite"),
            PROGRAM,
            &settings,
        )
        .expect("a script");
        fs::write(folder.join("app.sh"), text).expect("the script");
        let stand_ins = r#"timeout() {
  echo noise
  echo "$NAME $*" >>"$ROOT/started"
  cp "$ROOT/source/run.py" "$ROOT/copied"
  if [ "$WROTE" = yes ]; then printf '{"cases":[]}' >"$ROOT/results/results.json"; fi
  return "$STATUS"
}
python3() { echo listening >>"$ROOT/listened"; }
sleep() { wait; exit 0; }
. "$SCRIPT"
"#;
        // App Service can start the container again.
        for _ in 0..2 {
            let output = Command::new("bash")
                .args(["-c", stand_ins])
                .env("ROOT", &root)
                .env("STATUS", status)
                .env("WROTE", wrote)
                .env("SCRIPT", folder.join("app.sh"))
                .output()
                .expect("a shell");
            assert!(output.status.success(), "{output:?}");
        }
        let read = |file: &str| fs::read_to_string(root.join(file)).expect(file);
        assert_eq!(read("home/site/program-0.txt"), expected);
        assert_eq!(read("copied"), "the program\n");
        assert_eq!(read("listened"), "listening\nlistening\n");
        let started = read("started");
        assert_eq!(started.lines().count(), 1, "{started}");
        assert!(
            started.starts_with("it's a value 1800 bash -euc cp -r /source /acceptance && "),
            "{started}"
        );
        fs::remove_dir_all(folder).expect("the folder is removed");
    }
}
