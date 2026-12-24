//! Runs the Blob and Queue tests of [Azurite](https://github.com/Azure/Azurite) (MIT license)
//! against Azure Double and checks each result against
//! `tests/acceptance/storage/azurite-tests/expected.toml`.
//!
//! The task builds the product image from the Linux executable it is given, and the tests image,
//! which fetches Azurite's pinned commit. It then starts a Podman pod with no network. For each
//! test file, it starts a new Azure Double in the pod, creates a storage account through Resource
//! Manager, and runs the file with Mocha and the account's key.

mod report;

use std::collections::hash_map::RandomState;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::hash::BuildHasher;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::Value;

use crate::client_endpoints::guard::Guard;
use crate::client_endpoints::{podman, podman_combined, podman_ok};
use crate::{package, workspace_root};
use report::{Expected, Results};

const USAGE: &str = "\
Usage: cargo xtask azurite-tests --azure-double <linux executable> [--build-option <option>]...
                                 [--output-directory <directory>]";
/// The suite's directory, relative to the workspace root.
const SUITE: &str = "tests/acceptance/storage/azurite-tests";
/// The product's image recipe and its tenant, which the storage acceptance suites share. The
/// recipe names the tenant by its path from the workspace root.
const PRODUCT: &str = "tests/acceptance/storage/Product.Containerfile";
const TENANT: &str = "tests/acceptance/storage/tenant.json";
const ACCOUNT: &str = "devstoreaccount1";
const RESOURCE_GROUP: &str = "azurite-tests";
/// The longest one test file may run, in seconds.
const FILE_SECONDS: &str = "900";

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    azure_double: Option<PathBuf>,
    build_flags: Vec<String>,
    output_directory: Option<PathBuf>,
}

/// Reads the arguments. An empty value means the same as leaving the option out.
fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(USAGE)?;
        if value.is_empty() {
            continue;
        }
        let slot = match flag.to_str() {
            Some("--build-option") => {
                options.build_flags.push(
                    value
                        .into_string()
                        .map_err(|value| format!("argument is not UTF-8: {}", value.display()))?,
                );
                continue;
            }
            Some("--azure-double") => &mut options.azure_double,
            Some("--output-directory") => &mut options.output_directory,
            _ => return Err(USAGE.into()),
        };
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(format!(
                "specify {} only once\n{USAGE}",
                flag.to_string_lossy()
            ));
        }
    }
    Ok(options)
}

/// Runs the tests. Returns success when the results match `expected.toml`.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, Podman isn't on `PATH`, an input can't be
/// read, an image can't be built, or the pod, a server, or its storage account can't start.
#[expect(
    clippy::disallowed_methods,
    reason = "contributor tooling draws a unique name and a scratch directory"
)]
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let options = parse(args)?;
    let executable = options.azure_double.ok_or(USAGE)?;
    if !podman(&["--version"]).is_ok_and(|status| status.success()) {
        return Err("azurite-tests needs Podman on PATH".into());
    }
    let root = workspace_root();
    let expected = Expected::parse(&fs::read_to_string(root.join(SUITE).join("expected.toml"))?)?;
    let tenant = Tenant::parse(&fs::read_to_string(root.join(TENANT))?)?;
    let pod = format!(
        "azurite-tests-{:08x}",
        RandomState::new().hash_one(0_u8) >> 32
    );
    let output = options
        .output_directory
        .unwrap_or_else(|| std::env::temp_dir().join(&pod));
    fs::create_dir_all(&output)?;
    // The build context holds the executable and the tenant, so it stays out of the results.
    let context = std::env::temp_dir().join(format!("{pod}-product"));
    let images = build(root, &executable, &context, &options.build_flags);
    let cleared = fs::remove_dir_all(&context);
    let images = images?;
    cleared?;
    let files = test_files(&images.tests)?;
    let mut failures = expected.unaccounted(&files);

    let mut guard = Guard::start()?;
    let created = podman_text(&["pod", "create", "--name", &pod, "--network", "none"]);
    let id = match created {
        Ok(text) => text.lines().last().unwrap_or_default().to_owned(),
        Err(error) => {
            guard.release()?;
            return Err(error);
        }
    };
    let session = Session {
        pod: &pod,
        images: &images,
        tenant: &tenant,
        output: &output,
    };
    let result = guard
        .watch(&id)
        .and_then(|()| session.run_all(&expected, &mut failures));
    let removed = podman_ok(&["pod", "rm", "--force", "--time", "0", &id]);
    let released = guard.release();
    let totals = result?;
    removed?;
    released?;

    let mut stdout = io::stdout().lock();
    writeln!(stdout, "Results: {}", output.display())?;
    writeln!(stdout, "{totals}")?;
    if failures.is_empty() {
        writeln!(stdout, "The results match expected.toml.")?;
        return Ok(ExitCode::SUCCESS);
    }
    for failure in &failures {
        writeln!(stdout, "FAIL {failure}")?;
    }
    writeln!(stdout, "{} check(s) failed.", failures.len())?;
    Ok(ExitCode::FAILURE)
}

struct Images {
    product: String,
    tests: String,
}

/// Builds the product image and the tests image, unless images with the same inputs exist.
fn build(
    root: &Path,
    executable: &Path,
    context: &Path,
    build_flags: &[String],
) -> Result<Images, Box<dyn Error>> {
    let mut contents = fs::read(executable).map_err(|error| {
        format!(
            "could not read the executable {}: {error}",
            executable.display()
        )
    })?;
    let tenant = context.join(TENANT);
    fs::create_dir_all(tenant.parent().ok_or("the tenant has no directory")?)?;
    fs::copy(executable, context.join("azure-double"))?;
    fs::copy(root.join(TENANT), &tenant)?;
    let recipe = root.join(PRODUCT);
    contents.extend(fs::read(&tenant)?);
    contents.extend(fs::read(&recipe)?);
    let product = format!(
        "localhost/azurite-tests-product:{}",
        &package::sha256_hex(&contents)[..12]
    );
    build_image(&product, &recipe, context, None, build_flags)?;

    let suite = root.join(SUITE);
    let recipe = suite.join("Containerfile");
    let mut contents = product.clone().into_bytes();
    contents.extend(fs::read(&recipe)?);
    contents.extend(fs::read(suite.join("double.patch"))?);
    let tests = format!(
        "localhost/azurite-tests:{}",
        &package::sha256_hex(&contents)[..12]
    );
    let product_argument = format!("PRODUCT_IMAGE={product}");
    build_image(
        &tests,
        &recipe,
        &suite,
        Some(&product_argument),
        build_flags,
    )?;
    Ok(Images { product, tests })
}

fn build_image(
    image: &str,
    recipe: &Path,
    context: &Path,
    build_arg: Option<&str>,
    build_flags: &[String],
) -> Result<(), Box<dyn Error>> {
    if podman(&["image", "exists", image])?.success() {
        return Ok(());
    }
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "Building {image}")?;
    stdout.flush()?;
    let recipe = recipe.display().to_string();
    let context = context.display().to_string();
    let mut args = vec!["build", "--quiet", "--tag", image, "--file", &recipe];
    if let Some(build_arg) = build_arg {
        args.extend(["--build-arg", build_arg]);
    }
    args.extend(build_flags.iter().map(String::as_str));
    args.push(&context);
    podman_ok(&args)
}

/// Runs Podman and returns its output, or an error that holds the output when it fails.
fn podman_text(args: &[&str]) -> Result<String, Box<dyn Error>> {
    let (status, text) = podman_combined(args)?;
    if status.success() {
        Ok(text)
    } else {
        Err(format!("podman {} failed with {status}:\n{text}", args[0]).into())
    }
}

/// The paths of the Blob and Queue test files in the tests image, relative to `tests/`.
fn test_files(image: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let text = podman_text(&[
        "run",
        "--rm",
        "--network",
        "none",
        image,
        "find",
        "tests/blob",
        "tests/queue",
        "-name",
        "*.test.ts",
    ])?;
    Ok(text
        .lines()
        .filter_map(|line| line.strip_prefix("tests/"))
        .map(str::to_owned)
        .collect())
}

/// The values of the synthetic tenant that creating a storage account needs.
#[derive(Debug, PartialEq, Eq)]
struct Tenant {
    id: String,
    subscription: String,
    client: String,
    secret: String,
}

impl Tenant {
    fn parse(text: &str) -> Result<Self, Box<dyn Error>> {
        let value: Value = serde_json::from_str(text)?;
        let field = |pointer: &str| {
            value
                .pointer(pointer)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("the tenant has no {pointer}"))
        };
        Ok(Self {
            id: field("/organization/id")?,
            subscription: field("/subscriptions/0/subscriptionId")?,
            client: field("/applications/0/appId")?,
            secret: field("/applications/0/passwordCredentials/0/secretText")?,
        })
    }
}

/// The pod of one run and what each test file's containers need.
struct Session<'a> {
    pod: &'a str,
    images: &'a Images,
    tenant: &'a Tenant,
    output: &'a Path,
}

impl Session<'_> {
    /// Runs each file of `expected`, adds what differs to `failures`, and returns the totals.
    fn run_all(
        &self,
        expected: &Expected,
        failures: &mut Vec<String>,
    ) -> Result<String, Box<dyn Error>> {
        let mut totals = report::Totals::default();
        for (file, listed) in &expected.files {
            let results = self.run_file(file)?;
            let mut stdout = io::stdout().lock();
            match &results {
                Ok(results) => {
                    totals.add(results, listed);
                    writeln!(stdout, "{file}: {}", results.summary())?;
                }
                Err(error) => writeln!(stdout, "{file}: {error}")?,
            }
            stdout.flush()?;
            failures.extend(report::compare(file, listed, results));
        }
        Ok(totals.to_string())
    }

    /// Runs one test file against a new server. The inner error says why Mocha reported no
    /// results.
    fn run_file(&self, file: &str) -> Result<Result<Results, String>, Box<dyn Error>> {
        let server = format!("{}-server", self.pod);
        let tests = format!("{}-tests", self.pod);
        podman_text(&[
            "run",
            "--detach",
            "--pod",
            self.pod,
            "--name",
            &server,
            &self.images.product,
            "start",
            "--blob-port",
            "10000",
            "--queue-port",
            "10001",
        ])?;
        podman_text(&[
            "run",
            "--detach",
            "--pod",
            self.pod,
            "--name",
            &tests,
            &self.images.tests,
            "sleep",
            "infinity",
        ])?;
        let key = self.create_account(&tests)?;
        let name = file.replace('/', "_");
        let key = format!("AZURE_DOUBLE_ACCOUNT_KEY={key}");
        let path = format!("tests/{file}");
        // Mocha exits with the number of failed tests, so its status says nothing more than the
        // report does.
        let (_, log) = podman_combined(&[
            "exec",
            "--env",
            &key,
            &tests,
            "timeout",
            FILE_SECONDS,
            "node_modules/.bin/mocha",
            "--require",
            "ts-node/register",
            "--require",
            "tests/double.js",
            "--timeout",
            "30000",
            "--exit",
            "--reporter",
            "json",
            "--reporter-option",
            "output=/tmp/results.json",
            &path,
        ])?;
        fs::write(self.output.join(format!("{name}.log")), &log)?;
        let (status, json) = podman_combined(&["exec", &tests, "cat", "/tmp/results.json"])?;
        let results = if status.success() {
            fs::write(self.output.join(format!("{name}.json")), &json)?;
            Results::parse(&json)
        } else {
            Err(format!("Mocha wrote no results; see {name}.log."))
        };
        let (_, server_log) = podman_combined(&["logs", &server])?;
        fs::write(self.output.join(format!("{name}.server.log")), server_log)?;
        podman_ok(&["rm", "--force", "--time", "0", &tests, &server])?;
        Ok(results)
    }

    /// Creates the storage account that the tests use and returns its first key. The first
    /// request waits until the server listens.
    fn create_account(&self, tests: &str) -> Result<String, Box<dyn Error>> {
        let Tenant {
            id,
            subscription,
            client,
            secret,
        } = self.tenant;
        let curl = |args: &[&str]| {
            let mut command = vec![
                "exec",
                tests,
                "curl",
                "--silent",
                "--show-error",
                "--fail-with-body",
                "--cacert",
                "/trust/product-root.pem",
                "--retry",
                "60",
                "--retry-connrefused",
                "--retry-delay",
                "1",
            ];
            command.extend(args);
            podman_text(&command)
        };
        let token = curl(&[
            &format!("https://localhost:7402/{id}/oauth2/v2.0/token"),
            "--data",
            &format!(
                "grant_type=client_credentials&client_id={client}&client_secret={secret}\
                 &scope=https://management.azure.com/.default"
            ),
        ])?;
        let authorization = format!("Authorization: Bearer {}", member(&token, "/access_token")?);
        let group = format!(
            "https://localhost:7401/subscriptions/{subscription}/resourcegroups/{RESOURCE_GROUP}"
        );
        let account = format!("{group}/providers/Microsoft.Storage/storageAccounts/{ACCOUNT}");
        let put = |url: &str, body: &str| {
            curl(&[
                url,
                "--request",
                "PUT",
                "--header",
                &authorization,
                "--header",
                "Content-Type: application/json",
                "--data",
                body,
            ])
        };
        put(
            &format!("{group}?api-version=2024-11-01"),
            r#"{"location":"westus"}"#,
        )?;
        put(
            &format!("{account}?api-version=2026-09-01"),
            r#"{"location":"westus","kind":"StorageV2","sku":{"name":"Standard_LRS"}}"#,
        )?;
        let keys = curl(&[
            &format!("{account}/listKeys?api-version=2026-09-01"),
            "--request",
            "POST",
            "--header",
            &authorization,
            "--header",
            "Content-Length: 0",
        ])?;
        member(&keys, "/keys/0/value")
    }
}

/// The text at `pointer` in a JSON response.
fn member(response: &str, pointer: &str) -> Result<String, Box<dyn Error>> {
    serde_json::from_str::<Value>(response)
        .ok()
        .and_then(|value| value.pointer(pointer)?.as_str().map(str::to_owned))
        .ok_or_else(|| format!("the response has no {pointer}: {response}").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn reads_the_options_and_leaves_out_empty_values() {
        let options = parse(args(&[
            "--azure-double",
            "a",
            "--build-option",
            "--network=host",
            "--output-directory",
            "",
        ]))
        .expect("the arguments are valid");
        assert_eq!(
            options,
            Options {
                azure_double: Some("a".into()),
                build_flags: vec!["--network=host".to_owned()],
                output_directory: None,
            }
        );
    }

    #[test]
    fn refuses_unknown_repeated_and_incomplete_arguments() {
        for list in [
            &["--other", "a"][..],
            &["--azure-double"],
            &["--azure-double", "a", "--azure-double", "b"],
        ] {
            assert!(parse(args(list)).is_err(), "{list:?}");
        }
    }

    #[test]
    fn reads_the_shared_tenant() {
        let text = fs::read_to_string(workspace_root().join(TENANT)).expect("the tenant");
        let tenant = Tenant::parse(&text).expect("the tenant is complete");
        assert_eq!(tenant.client, "22222222-2222-4222-8222-222222222222");
        Tenant::parse("{}").expect_err("an empty tenant is incomplete");
    }
}
