use std::fs;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use super::super::{Names, Program, entra};
use super::{START, create, is_site, script, test};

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
    assert!(commands[0].contains(" --headers If-Match=* "));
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
            "noise\nThe program ran longer than 3600 seconds.\n",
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
  printenv DOTNET_CLI_TELEMETRY_OPTOUT >"$ROOT/opted-out"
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
                .env_remove("DOTNET_CLI_TELEMETRY_OPTOUT")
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
        assert_eq!(read("opted-out"), "1\n");
        assert_eq!(read("listened"), "listening\nlistening\n");
        let started = read("started");
        assert_eq!(started.lines().count(), 1, "{started}");
        assert!(
            started.starts_with("it's a value 3600 bash -euc cp -r /source /acceptance && "),
            "{started}"
        );
        fs::remove_dir_all(folder).expect("the folder is removed");
    }
}

/// App Service's requests, scanners, and clients that leave reach the listener at any time, and the
/// app must still answer. The Python listener is skipped on a machine without python3.
#[expect(
    clippy::print_stderr,
    reason = "A skipped test says why in its output."
)]
#[test]
fn both_listeners_answer_after_an_idle_and_a_reset_connection() {
    let (listener, _) = START
        .split_once("if [ -e \"$printed\" ]")
        .expect("the listener");
    for python in ["0", "1"] {
        if python == "0" && Command::new("python3").arg("--version").output().is_err() {
            eprintln!("skipped: this machine has no python3 to run the Python listener");
            continue;
        }
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .and_then(|free| free.local_addr())
            .expect("a free port")
            .port();
        let text = listener.replace("80)", &format!("{port})"));
        let text = text.replace("=> 80,", &format!("=> {port},"));
        // The listener ends when this test closes the shell's input.
        let mut shell = Command::new("bash")
            .args([
                "-c",
                &format!("command() {{ return {python}; }}\n{text}cat\nkill $!"),
            ])
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("a shell");
        let connect = || {
            for _ in 0..500 {
                if let Ok(stream) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) {
                    return stream;
                }
                thread::sleep(Duration::from_millis(20));
            }
            panic!("the listener {python} doesn't listen");
        };
        let _idle = connect();
        let reset = r#"$c = IO::Socket::INET->new("127.0.0.1:$ARGV[0]") or die $@;
print $c "GET / HTTP/1.1\r\n"; $c->flush;
setsockopt $c, SOL_SOCKET, SO_LINGER, pack "ii", 1, 0; close $c"#;
        for _ in 0..3 {
            let status = Command::new("perl")
                .args(["-MIO::Socket", "-e", reset, &port.to_string()])
                .status()
                .expect("perl");
            assert!(status.success());
        }
        let mut client = connect();
        client
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("a time limit");
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: app\r\n\r\n")
            .expect("a request");
        let mut answer = String::new();
        client.read_to_string(&mut answer).expect("an answer");
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
        drop(shell.stdin.take());
        shell.wait().expect("the shell ends");
    }
}
