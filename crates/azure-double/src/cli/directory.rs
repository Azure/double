//! `azure-double directory check`: checks a tenant document, the file `azure-double tenant import`
//! reads, with the same check the import makes, without starting Azure Double.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::process::ExitCode;

use azure_double_directory::{Collection, DOCUMENT_REFERENCE, Problem};
use azure_double_provider::BODY_LIMIT;
use serde_json::{Map, Value, json};

const HELP: &str = "\
Usage: azure-double directory <command> [arguments]

Commands:
  check <file>  Check a tenant document, as tenant import reads it.

Options:
  --help        Show this help.
";
const CHECK_USAGE: &str = "Usage: azure-double directory check <file>";

pub(super) fn run(args: impl Iterator<Item = OsString>) -> io::Result<ExitCode> {
    let mut args = args;
    let Some(command) = args.next() else {
        return usage_error("Missing directory command", None);
    };

    if command == "--help" {
        return help(args);
    }
    if command != "check" {
        return usage_error("Unknown directory command", Some(&command));
    }

    let Some(path) = args.next() else {
        return usage_error("Missing tenant document", None);
    };
    if path == "--help" {
        return help(args);
    }
    if let Some(extra) = args.next() {
        return usage_error("Unexpected argument", Some(&extra));
    }

    check_file(&path)
}

fn help(mut args: impl Iterator<Item = OsString>) -> io::Result<ExitCode> {
    if let Some(extra) = args.next() {
        return usage_error("Unexpected argument", Some(&extra));
    }
    io::stdout().lock().write_all(HELP.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

fn usage_error(problem: &str, argument: Option<&OsStr>) -> io::Result<ExitCode> {
    let mut stderr = io::stderr().lock();
    if let Some(argument) = argument {
        let argument = argument.to_string_lossy();
        writeln!(
            stderr,
            "{problem} \"{}\". {CHECK_USAGE}",
            argument.escape_debug()
        )?;
    } else {
        writeln!(stderr, "{problem}. {CHECK_USAGE}")?;
    }
    Ok(ExitCode::from(2))
}

/// Reads the tenant document at `path` and checks it. Prints the tenant's id and how many of each
/// resource it holds, or the problem to fix.
fn check_file(path: &OsStr) -> io::Result<ExitCode> {
    let document = match read(path) {
        Ok(document) => document,
        Err(problem) => return report(&problem),
    };
    if let Some(problem) = too_large(&document) {
        return report(&problem);
    }
    match azure_double_directory::check(&document, azure_double_arm::is_role) {
        Ok(tenant) => {
            let mut counts = Map::new();
            counts.insert("valid".to_owned(), Value::Bool(true));
            counts.insert("tenant".to_owned(), Value::from(tenant.id()));
            for collection in &Collection::ALL[1..] {
                counts.insert(
                    collection.name().to_owned(),
                    Value::from(tenant.resources(*collection).count()),
                );
            }
            writeln!(io::stdout().lock(), "{}", Value::Object(counts))?;
            Ok(ExitCode::SUCCESS)
        }
        Err(problem) => report(&problem),
    }
}

/// The JSON object in the file at `path`, without a leading UTF-8 byte order mark: the tenant
/// document that `directory check` checks and that `start` imports as a seed. A problem says that
/// the file can't be read, isn't valid JSON, or isn't an object, and never repeats the file's text,
/// which may hold passwords.
pub(super) fn read(path: &OsStr) -> Result<Map<String, Value>, Problem> {
    let problem = |path: &str, message: String| Problem {
        path: path.to_owned(),
        message,
        reference: DOCUMENT_REFERENCE,
    };
    let bytes = fs::read(path).map_err(|_unreadable| {
        problem(
            "file",
            "The file can't be read. Check that it exists and that you can read it.".to_owned(),
        )
    })?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(document)) => Ok(document),
        Ok(_) => Err(problem(
            "document",
            "needs to be a JSON object: a tenant document, which tenant import reads.".to_owned(),
        )),
        Err(error) => Err(problem(
            "document",
            format!(
                "isn't valid JSON: the first error is at line {} column {}.",
                error.line(),
                error.column()
            ),
        )),
    }
}

fn report(problem: &Problem) -> io::Result<ExitCode> {
    let report = json!({
        "valid": false,
        "errors": [{
            "path": problem.path,
            "message": problem.message,
            "doc": problem.reference,
        }],
    });
    writeln!(io::stderr().lock(), "{report}")?;
    Ok(ExitCode::FAILURE)
}

/// The problem with a document that `tenant import` can't send: the import sends
/// `{"document": ...}` as compact JSON, and the management API refuses a request body over
/// [`BODY_LIMIT`] before it reads the document.
fn too_large(document: &Map<String, Value>) -> Option<Problem> {
    /// Counts the bytes written to it.
    struct Count(usize);
    impl Write for Count {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0 += buf.len();
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut body = Count(0);
    serde_json::to_writer(&mut body, &json!({ "document": document }))
        .expect("a JSON value serializes");
    (body.0 > BODY_LIMIT).then(|| Problem {
        path: "document".to_owned(),
        message: format!(
            "is larger than {} MiB as tenant import sends it, the most a management request can send. Import fewer resources, then add the rest with tenant resource set.",
            BODY_LIMIT / (1024 * 1024)
        ),
        reference: DOCUMENT_REFERENCE,
    })
}
