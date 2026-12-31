//! An App Service app with a managed identity, and the test programs that run in it.
//!
//! App Service gives an app another endpoint for its identity's tokens than a virtual machine has.
//! The app runs each program's image with a startup script, which this uploads. The app answers each
//! request from the internet with an empty page.

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use super::entra::{self, retry, tag};
use super::machine::{PRINT, client_of, command, files, quote, results};
use super::{Names, Program, REGION, Results, Setting, TIME_LIMIT};
use crate::moment::Moment;

/// The host of the site that manages an app's files, after the app's name.
const SITE: &str = ".scm.azurewebsites.net";

/// The app's image until a program sets its own. The app has no Always On until then, so this image
/// doesn't start without a request.
const PLACEHOLDER: &str = "mcr.microsoft.com/appsvc/staticsite:latest";

/// How long a run looks for a program's results, and the pause between two looks. That is longer
/// than App Service takes to download an image and a program may run. One look can take minutes,
/// because App Service holds a request for the app's files while a container starts.
const LONGEST: Duration = Duration::from_millis(if cfg!(test) { 1000 } else { 4_200_000 });
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 15_000 });

/// The start of the script. It answers requests on port 80 with an empty page, because App Service
/// holds requests for the app's files until the app answers one, and in the end stops an app that
/// doesn't. The .NET image has Perl and no Python. Either listener keeps answering while another
/// connection is idle and after a client resets one. The script leaves what it prints in a file that
/// the run reads, and then keeps the container from ending. App Service can start the script again,
/// so it runs a program once.
const START: &str = r#"if command -v python3 >/dev/null; then
  python3 -c 'import socketserver
class Answer(socketserver.StreamRequestHandler):
  def handle(self):
    while self.rfile.readline().strip(): pass
    self.wfile.write(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
socketserver.ThreadingTCPServer(("", 80), Answer).serve_forever()' &
else
  perl -MIO::Socket -e '$s = IO::Socket::INET->new(LocalPort => 80, Listen => 9) or die $@;
$SIG{CHLD} = "IGNORE";
while (1) { $c = $s->accept or next; if (fork // 1) { close $c; next } alarm 60;
while (<$c>) { last if /^\s*$/ }
print $c "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"; exit }' &
fi
if [ -e "$printed" ]; then sleep infinity; fi
log=$(mktemp)
part=$(mktemp "$printed.XXXXXX")
exec 3>"$part" >"$log" 2>&1
finish() {
  mv "$part" "$printed"
  sleep infinity
}
trap 'tail -c 2500 "$log" >&3; finish' EXIT
mkdir "$work/source" "$work/results"
"#;

/// Whether `url` is on the site that manages an app's files.
pub(super) fn is_site(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split('/').next())
        .is_some_and(|host| host.ends_with(SITE))
}

/// The address of a file in the app's `/home/site` folder, which outlasts its containers.
fn address(names: &Names, file: &str) -> String {
    format!("https://{}{SITE}/api/vfs/site/{file}", names.account)
}

/// Creates the app with a system-assigned identity that has no role, and returns the settings with
/// which a program checks the identity.
pub(super) fn create(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    private: &mut entra::Made,
) -> Result<Vec<Setting>, Box<dyn Error>> {
    let Names { group, account, .. } = names;
    let app = ["--name", account, "--resource-group", group];
    let quiet = ["--output", "none"];
    let tag = tag(names);
    let mut run = |command: &[&str], options: &[&str]| az(&[command, &app, options].concat());
    run(
        &["appservice", "plan", "create"],
        &[
            &[
                "--location",
                REGION,
                "--is-linux",
                "--sku",
                "B1",
                "--tags",
                &tag,
            ][..],
            &quiet,
        ]
        .concat(),
    )?;
    run(
        &["webapp", "create"],
        &[
            &["--plan", account, "--container-image-name", PLACEHOLDER][..],
            &["--assign-identity", "[system]", "--https-only", "true"],
            &["--basic-auth", "Disabled", "--tags", &tag],
            &quiet,
        ]
        .concat(),
    )?;
    let object = run(
        &["webapp", "identity", "show"],
        &["--query", "principalId", "--output", "tsv"],
    )?;
    let client = client_of(az, private, &object)?;
    Ok(vec![
        ("MANAGED_IDENTITY_AZURE_APP_OBJECT", object),
        ("MANAGED_IDENTITY_AZURE_APP_CLIENT", client),
    ])
}

/// Builds and runs the test program in the app, and returns the results it writes. `source` is the
/// suite's folder, `folder` is the program's own, and `image` is the one it is built and run in.
pub(super) fn test(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    names: &Names,
    source: &Path,
    folder: &Path,
    image: &str,
    program: Program,
    settings: &[Setting],
) -> Result<Results, Box<dyn Error>> {
    let name = folder
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("the program's folder has no name")?;
    let (file, printed) = (format!("{name}.sh"), format!("{name}.txt"));
    let local = folder.join("app.sh");
    fs::write(&local, script("", &printed, source, program, settings)?)?;
    let path = local.display().to_string();
    // The site can take a while to answer for a new app.
    retry(
        az,
        &[
            "rest",
            "--method",
            "put",
            "--url",
            &address(names, &file),
            "--body",
            &format!("@{path}"),
            // Without it, the site refuses a file that exists, as after a try whose answer was lost.
            "--headers",
            "If-Match=*",
            "--output",
            "none",
        ],
    )
    // The path can hold the user's name.
    .map_err(|error| error.replace(&path, "app.sh"))?;
    let app = [
        "--name",
        &names.account,
        "--resource-group",
        &names.group,
        "--output",
        "none",
    ];
    let container = [
        &["webapp", "config", "container", "set"][..],
        &app,
        &["--container-image-name", image],
        &["--enable-app-service-storage", "true"],
    ];
    az(&container.concat())?;
    let start = format!("bash /home/site/{file}");
    let config = [
        &["webapp", "config", "set"][..],
        &app,
        &["--startup-file", &start, "--always-on", "true"],
    ];
    az(&config.concat())?;
    results(&wait(az, &address(names, &printed))?)
}

/// Reads the file at `url`, which the script writes when the program ends.
fn wait(
    az: &mut impl FnMut(&[&str]) -> Result<String, String>,
    url: &str,
) -> Result<String, String> {
    let started = Moment::now();
    loop {
        match az(&["rest", "--method", "get", "--url", url]) {
            Ok(printed) => return Ok(printed),
            Err(problem) if started.elapsed() > LONGEST => {
                return Err(format!(
                    "The app wrote no results in the time it had. The last answer: {problem}"
                ));
            }
            Err(_) => thread::sleep(PAUSE),
        }
    }
}

/// The script that builds and runs the program in the app's container, with the program's files in
/// it. It leaves what it prints in `printed` in the app's folder. `root` is empty in Azure.
fn script(
    root: &str,
    printed: &str,
    source: &Path,
    program: Program,
    settings: &[Setting],
) -> Result<String, Box<dyn Error>> {
    let mut script = format!(
        "set -eu\nwork={}\nprinted={}\n{START}",
        quote(root),
        quote(&format!("{root}/home/site/{printed}"))
    );
    script.push_str(&files(source, program)?);
    script.push_str("export DOTNET_CLI_TELEMETRY_OPTOUT=1\n");
    for (name, value) in settings {
        writeln!(script, "export {name}={}", quote(value))?;
    }
    let command = quote(&command(program)?);
    writeln!(
        script,
        "timeout {TIME_LIMIT} bash -euc {command} || {{
  status=$?
  if [ $status = 124 ]; then echo 'The program ran longer than {TIME_LIMIT} seconds.'; fi
  exit $status
}}"
    )?;
    script.push_str(PRINT);
    writeln!(script, "finish")?;
    Ok(script)
}

#[cfg(test)]
mod tests;
