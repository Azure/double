//! Builds one acceptance suite's images from this checkout and runs the acceptance check on it.
//!
//! Each suite file names its images, such as `localhost/graph-client`. This task builds them and
//! runs the check on a copy of the suite file that holds the images' IDs, so a suite runs on any
//! machine with Podman, and another build on the same engine can't change what a run tests. The
//! product is a static Linux build, which runs in every suite's product image. The report is in
//! `target/acceptance-suite/<suite>`, with a `/` in the suite's name written as `-`, and each run
//! builds in its own directory there. `--tools-image` names a tools image that Podman already has,
//! so that CI builds it once for all of its suite jobs.
//!
//! With `--azure`, the task runs the suite's client tests against Azure instead, as [`azure`]
//! describes, and writes `azure-report.json` there.

use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitCode, Stdio};

use crate::{cargo, engine, package, succeeded, workspace_root};
use dotnet::{DOTNET_SDK, dotnet_run, mount, pinned_image};

const USAGE: &str = "Usage: cargo xtask acceptance-suite <suite> [--executable <file>] [--tools-image <image>]\n       cargo xtask acceptance-suite <suite> --azure <subscription> --test-tenant <tenant-id>";
const ENGINE: &str = "podman";
/// The directory that holds every suite, relative to the workspace root.
const ROOT: &str = "tests/acceptance";
/// The name the suite files give the acceptance check's tools image.
const TOOLS: &str = "localhost/acceptance-check-tools";
/// The directory of the .NET program that makes the test certificates, under `tests/acceptance`.
const CERTIFICATE_PROGRAM: &str = "graph";
const LOCATIONS: &str = "crates/azure-double-arm/src/public-locations.json";
/// The variable in which the operator approves the tools image of a suite with addresses.
const APPROVAL: &str = "ACCEPTANCE_TOOLS_IMAGE";

/// The cases that the Service Bus driver skips on Azure, in the order of its own table, which gives
/// the reasons.
const SERVICE_BUS_SKIPS: [&str; 7] = [
    "namespace-recreate-old-signature",
    "entity-recreate-old-links",
    "queue-update-ends-links",
    "subscription-update-in-use-refused",
    "detached-link-late-settlement",
    "management-replies-settled",
    "management-link-queue-delete",
];

/// Why the Service Bus and Event Hubs suites aren't compared with Azure's recorded exchanges.
const OVER_AMQP: &str = "Its client sends and receives over AMQP, and a recording holds HTTP requests. \
                         Only its sign-in and management requests are HTTP.";

/// Why the Graph suites aren't compared with Azure's recorded exchanges.
const GRAPH_UNRECORDED: &str = "Its program doesn't record the headers and bodies of its \
                                requests to Microsoft Graph and of the answers.";

/// Why the managed identity suite isn't compared with Azure's recorded exchanges.
const IDENTITY_UNRECORDED: &str = "Its programs don't record the headers and bodies of their \
                                   requests and of the answers. Most answers hold access tokens.";

/// What a suite's build context needs beyond the product and the suite's own files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Input {
    /// A test certificate authority in `fixture`, and the product's root beside it.
    Certificates,
    /// The compiled .NET test program in `dotnet`.
    DotnetHarness,
    /// The recorded regions the location tests compare with, at their path in the repository.
    RecordedLocations,
}

/// An image a suite's clients run in.
struct Client {
    image: &'static str,
    /// Relative to the suite's directory.
    containerfile: &'static str,
    /// Whether the Containerfile copies files from the product image.
    from_product: bool,
}

struct Suite {
    /// The suite's directory under `tests/acceptance`.
    name: &'static str,
    /// Relative to `tests/acceptance`.
    product: &'static str,
    clients: &'static [Client],
    input: Option<Input>,
    /// The test programs that can also run against Azure, if the suite has any.
    azure: Option<azure::Client>,
}

const fn client(image: &'static str, containerfile: &'static str) -> Client {
    Client {
        image,
        containerfile,
        from_product: false,
    }
}

/// Every directory under `tests/acceptance` that holds a `suite.toml`. A test fails when one is
/// missing here, or is missing from the CI job and isn't listed in the tests as waiting.
const SUITES: &[Suite] = &[
    Suite {
        name: "arm",
        product: "arm/Product.Containerfile",
        clients: &[
            client("localhost/arm-locations-sdk-client", "Sdk.Containerfile"),
            client("localhost/arm-locations-cli-client", "Cli.Containerfile"),
        ],
        input: Some(Input::RecordedLocations),
        azure: None,
    },
    Suite {
        name: "graph",
        product: "graph/Product.Containerfile",
        clients: &[client("localhost/graph-client", "Client.Containerfile")],
        input: Some(Input::Certificates),
        azure: Some(azure::Client {
            programs: &[azure::Program::Dotnet {
                folder: ".",
                assembly: "Graph.Acceptance.dll",
            }],
            fixture: azure::Fixture::Directory,
            skips: None,
            not_compared: Some(GRAPH_UNRECORDED),
        }),
    },
    Suite {
        name: "graph/python",
        product: "graph/Product.Containerfile",
        clients: &[client(
            "localhost/graph-python-client",
            "Client.Containerfile",
        )],
        input: Some(Input::Certificates),
        azure: Some(azure::Client {
            programs: &[azure::Program::Python {
                folder: ".",
                script: "run_azure.py",
            }],
            fixture: azure::Fixture::Directory,
            skips: None,
            not_compared: Some(GRAPH_UNRECORDED),
        }),
    },
    Suite {
        name: "event-hubs",
        product: "event-hubs/Product.Containerfile",
        clients: &[Client {
            image: "localhost/event-hubs-client",
            containerfile: "Client.Containerfile",
            from_product: true,
        }],
        input: None,
        azure: Some(azure::Client {
            programs: &[azure::Program::Dotnet {
                folder: ".",
                assembly: "EventHubsAcceptance.dll",
            }],
            fixture: azure::Fixture::EventHubs,
            skips: None,
            not_compared: Some(OVER_AMQP),
        }),
    },
    Suite {
        name: "event-hubs/python",
        product: "event-hubs/Product.Containerfile",
        clients: &[Client {
            image: "localhost/event-hubs-python-client",
            containerfile: "Client.Containerfile",
            from_product: true,
        }],
        input: None,
        azure: None,
    },
    Suite {
        name: "compute",
        product: "arm/Product.Containerfile",
        clients: &[client("localhost/compute-sdk", "Client.Containerfile")],
        input: None,
        azure: None,
    },
    Suite {
        name: "entra",
        product: "arm/Product.Containerfile",
        clients: &[client(
            "localhost/entra-python-client",
            "Client.Containerfile",
        )],
        input: None,
        azure: None,
    },
    Suite {
        name: "key-vault",
        product: "key-vault/Product.Containerfile",
        clients: &[client("localhost/key-vault-client", "Client.Containerfile")],
        input: Some(Input::DotnetHarness),
        azure: Some(azure::Client {
            programs: &[
                azure::Program::Dotnet {
                    folder: "dotnet",
                    assembly: "KeyVaultAcceptance.dll",
                },
                azure::Program::Python {
                    folder: ".",
                    script: "run_azure.py",
                },
            ],
            fixture: azure::Fixture::Vault,
            skips: None,
            not_compared: None,
        }),
    },
    Suite {
        name: "managed-identity",
        product: "managed-identity/Product.Containerfile",
        clients: &[
            Client {
                image: "localhost/managed-identity-3:client-dotnet",
                containerfile: "Client.Containerfile",
                from_product: true,
            },
            client(
                "localhost/managed-identity-3:client-python",
                "Python.Containerfile",
            ),
        ],
        input: None,
        azure: Some(azure::Client {
            programs: &[
                azure::Program::Dotnet {
                    folder: "dotnet",
                    assembly: "ManagedIdentityAcceptance.dll",
                },
                azure::Program::Python {
                    folder: "python",
                    script: "run_azure.py",
                },
            ],
            fixture: azure::Fixture::MachineAndApp,
            skips: None,
            not_compared: Some(IDENTITY_UNRECORDED),
        }),
    },
    Suite {
        name: "service-bus",
        product: "service-bus/Product.Containerfile",
        clients: &[Client {
            image: "localhost/service-bus-client",
            containerfile: "Client.Containerfile",
            from_product: true,
        }],
        input: None,
        azure: Some(azure::Client {
            programs: &[azure::Program::Dotnet {
                folder: ".",
                assembly: "ServiceBusAcceptance.dll",
            }],
            fixture: azure::Fixture::ServiceBus,
            skips: Some(&SERVICE_BUS_SKIPS),
            not_compared: Some(OVER_AMQP),
        }),
    },
    Suite {
        name: "service-bus/python",
        product: "service-bus/Product.Containerfile",
        clients: &[Client {
            image: "localhost/service-bus-python-client",
            containerfile: "Client.Containerfile",
            from_product: true,
        }],
        input: None,
        azure: None,
    },
    Suite {
        name: "storage",
        product: "storage/Product.Containerfile",
        clients: &[Client {
            image: "localhost/storage-client",
            containerfile: "Client.Containerfile",
            from_product: true,
        }],
        input: None,
        azure: Some(azure::Client {
            programs: &[azure::Program::Dotnet {
                folder: ".",
                assembly: "QueueAcceptance.dll",
            }],
            fixture: azure::Fixture::QueueAccount,
            skips: None,
            not_compared: None,
        }),
    },
    Suite {
        name: "storage/javascript",
        product: "storage/Product.Containerfile",
        clients: &[Client {
            image: "localhost/storage-javascript-client",
            containerfile: "Client.Containerfile",
            from_product: true,
        }],
        input: None,
        azure: Some(azure::Client {
            programs: &[azure::Program::Node("run.mjs")],
            fixture: azure::Fixture::BlobAndQueue,
            skips: None,
            not_compared: None,
        }),
    },
    Suite {
        name: "storage/lifecycle",
        product: "storage/Product.Containerfile",
        clients: &[
            Client {
                image: "localhost/storage-lifecycle-cli",
                containerfile: "Client.Containerfile",
                from_product: true,
            },
            Client {
                image: "localhost/storage-lifecycle-queue",
                containerfile: "../Client.Containerfile",
                from_product: true,
            },
            Client {
                image: "localhost/storage-lifecycle-blob",
                containerfile: "../blob/Client.Containerfile",
                from_product: true,
            },
        ],
        input: None,
        azure: None,
    },
    Suite {
        name: "storage/listing",
        product: "storage/listing/Product.Containerfile",
        clients: &[Client {
            image: "localhost/storage-listing-cli",
            containerfile: "Client.Containerfile",
            from_product: true,
        }],
        input: None,
        azure: None,
    },
    Suite {
        name: "storage/update",
        product: "storage/listing/Product.Containerfile",
        clients: &[Client {
            image: "localhost/storage-account-metadata-acceptance-cli",
            containerfile: "Client.Containerfile",
            from_product: true,
        }],
        input: None,
        azure: None,
    },
    Suite {
        name: "storage/blob",
        product: "storage/Product.Containerfile",
        clients: &[Client {
            image: "localhost/storage-blob-client",
            containerfile: "Client.Containerfile",
            from_product: true,
        }],
        input: None,
        azure: Some(azure::Client {
            programs: &[azure::Program::Dotnet {
                folder: ".",
                assembly: "BlobAcceptance.dll",
            }],
            fixture: azure::Fixture::BlobAccount,
            skips: None,
            not_compared: None,
        }),
    },
    Suite {
        name: "app-configuration",
        product: "app-configuration/Product.Containerfile",
        clients: &[
            Client {
                image: "localhost/app-configuration-client",
                containerfile: "Client.Containerfile",
                from_product: true,
            },
            Client {
                image: "localhost/app-configuration-java-client",
                containerfile: "java/Client.Containerfile",
                from_product: true,
            },
        ],
        input: None,
        azure: None,
    },
];

/// What a run tests.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    /// The static executable this checkout builds.
    Build,
    /// A static Linux `azure-double` that is already built.
    Executable(PathBuf),
    /// Azure itself, in the subscription with this ID or name.
    Azure {
        subscription: String,
        /// The ID of the tenant for tests, which the subscription must be in.
        test_tenant: String,
        client: &'static azure::Client,
    },
}

struct Options {
    suite: &'static Suite,
    target: Target,
    /// A tools image that Podman already has, to use instead of building one.
    tools_image: Option<String>,
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Options, String> {
    let mut args = args.into_iter();
    let names = || {
        let names = |suites: &mut dyn Iterator<Item = &Suite>| {
            suites
                .map(|suite| suite.name)
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!(
            "{USAGE}\nSuites: {}.\nSuites that run against Azure: {}.",
            names(&mut SUITES.iter()),
            names(&mut SUITES.iter().filter(|suite| suite.azure.is_some()))
        )
    };
    let name = args.next().ok_or_else(names)?;
    let suite = SUITES
        .iter()
        .find(|suite| name == suite.name)
        .ok_or_else(names)?;
    let text = |value: OsString| {
        value
            .into_string()
            .ok()
            .filter(|value| !value.is_empty() && !value.starts_with('-'))
            .ok_or_else(names)
    };
    let mut target = None;
    let mut tools_image = None;
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(names)?;
        match (flag.to_str(), &suite.azure) {
            (Some("--executable"), _) if target.is_none() => {
                target = Some(Target::Executable(PathBuf::from(value)));
            }
            (Some("--tools-image"), _) if tools_image.is_none() => {
                tools_image = Some(text(value)?);
            }
            (Some("--azure"), Some(client)) if target.is_none() => {
                let subscription = text(value)?;
                if args.next().is_none_or(|flag| flag != "--test-tenant") {
                    return Err(names());
                }
                target = Some(Target::Azure {
                    subscription,
                    test_tenant: text(args.next().ok_or_else(names)?)?,
                    client,
                });
            }
            _ => return Err(names()),
        }
    }
    let target = target.unwrap_or(Target::Build);
    // A run against Azure starts no tools image.
    if tools_image.is_some() && matches!(target, Target::Azure { .. }) {
        return Err(names());
    }
    Ok(Options {
        suite,
        target,
        tools_image,
    })
}

/// Builds the suite's images and runs the acceptance check with its control run, or runs the
/// suite's client tests against Azure. Exits with the check's status.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, an input or image can't be built, or an Azure
/// run can't create or delete its resources.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let Options {
        suite,
        target,
        tools_image,
    } = parse(args)?;
    let tools_image = tools_image.as_deref();
    let root = workspace_root();
    let directory = suite_directory(root, suite);
    let work = directory.join(format!("run-{}", process::id()));
    if work.exists() {
        fs::remove_dir_all(&work)?;
    }
    fs::create_dir_all(&work)?;
    let report = directory.join(match target {
        Target::Azure { .. } => "azure-report.json",
        Target::Build | Target::Executable(_) => "report.json",
    });
    if report.exists() {
        fs::remove_file(&report)?;
    }
    let status = match target {
        Target::Build => build_executable(root).and_then(|executable| {
            build_and_check(root, &work, suite, &executable, tools_image, &report)
        }),
        Target::Executable(executable) => {
            build_and_check(root, &work, suite, &executable, tools_image, &report)
        }
        Target::Azure {
            subscription,
            test_tenant,
            client,
        } => {
            let account = azure::Account {
                subscription: &subscription,
                test_tenant: &test_tenant,
            };
            azure::run(root, &work, suite, client, &account, &report)
        }
    };
    let cleaned = fs::remove_dir_all(&work);
    // The run's own error can name resources that are still in Azure, so it comes first.
    let status = status?;
    cleaned?;
    Ok(status)
}

/// Where a suite's report goes. Each suite has its own directory, so a suite whose name starts
/// with another's doesn't write inside it.
fn suite_directory(root: &Path, suite: &Suite) -> PathBuf {
    root.join("target/acceptance-suite")
        .join(suite.name.replace('/', "-"))
}

/// The tag of the tools image this checkout builds or is given. The check takes the image of a
/// suite with addresses by name and digest, so it keeps a name, one that no other checkout's build
/// takes.
fn tools_tag(root: &Path) -> String {
    let checkout = package::sha256_hex(root.as_os_str().as_encoded_bytes());
    format!("{TOOLS}:{}", &checkout[..16])
}

fn build_and_check(
    root: &Path,
    work: &Path,
    suite: &Suite,
    executable: &Path,
    tools_image: Option<&str>,
    report: &Path,
) -> Result<ExitCode, Box<dyn Error>> {
    let context = work.join("context");
    copy_tree(&root.join(ROOT), &context.join(ROOT))?;
    fs::copy(executable, context.join("azure-double"))
        .map_err(|error| format!("could not copy {}: {error}", executable.display()))?;

    let tools = match tools_image {
        Some(image) => given_tools(root, image)?,
        None => build_tools(root, work)?,
    };
    match suite.input {
        Some(Input::Certificates) => make_certificates(&context)?,
        Some(Input::DotnetHarness) => {
            build_harness(&context, &context.join(ROOT).join(suite.name))?;
        }
        Some(Input::RecordedLocations) => {
            let recorded = context.join(LOCATIONS);
            fs::create_dir_all(recorded.with_file_name(""))?;
            fs::copy(root.join(LOCATIONS), recorded)?;
        }
        None => {}
    }
    let iid = work.join("image-id");
    let product = build_image(&context, &iid, suite.product, &[])?;
    if suite.input == Some(Input::Certificates) {
        let root_certificate = engine::output_ok(
            ENGINE,
            &[
                "run",
                "--rm",
                "--network",
                "none",
                "--entrypoint",
                "cat",
                &product,
                "/fixture/product-root.pem",
            ],
        )?;
        fs::write(
            context.join("fixture/product-root.pem"),
            root_certificate.stdout,
        )?;
    }
    // A Containerfile names a local image by its ID without the algorithm.
    let product_argument = format!("PRODUCT_IMAGE={}", product.trim_start_matches("sha256:"));
    let mut images = Vec::new();
    for client in suite.clients {
        let containerfile = format!("{}/{}", suite.name, client.containerfile);
        let arguments: &[&str] = if client.from_product {
            &["--build-arg", &product_argument]
        } else {
            &[]
        };
        let built = build_image(&context, &iid, &containerfile, arguments)?;
        images.push((client.image, built));
    }
    check(root, work, suite, &product, &tools, &images, report)
}

/// Builds the static executable for this machine's architecture, as the release does.
fn build_executable(root: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let target = format!("{}-unknown-linux-musl", env::consts::ARCH);
    // Naming the directory keeps CARGO_TARGET_DIR from sending the build elsewhere, which would
    // leave an older executable here to be tested.
    let output = root.join("target");
    stream(
        Command::new(cargo())
            .current_dir(root)
            .args(["build", "--locked", "--package", "azure-double"])
            .args(["--target", &target, "--target-dir"])
            .arg(&output),
    )?;
    Ok(output.join(target).join("debug/azure-double"))
}

/// Gives a tools image that Podman already has the tag of this checkout's build, and returns its
/// ID. It doesn't pull an image that Podman lacks.
fn given_tools(root: &Path, image: &str) -> Result<String, Box<dyn Error>> {
    let inspected = engine::output_ok(ENGINE, &["image", "inspect", "--format", "{{.Id}}", image])?;
    let id = format!("sha256:{}", String::from_utf8(inspected.stdout)?.trim());
    engine::output_ok(ENGINE, &["tag", &id, &tools_tag(root)])?;
    Ok(id)
}

/// Builds the check's tools image and returns its ID.
fn build_tools(root: &Path, work: &Path) -> Result<String, Box<dyn Error>> {
    let printed = Command::new("sh")
        .arg("xtask/ci/build-args.sh")
        .current_dir(root)
        .output()?;
    let arguments = work.join("build-args");
    fs::write(&arguments, succeeded(printed, "xtask/ci/build-args.sh")?)?;
    let iid = work.join("tools-id");
    stream(
        Command::new(ENGINE)
            .current_dir(root.join("factory/checks/acceptance"))
            .args(["build", "--build-arg-file"])
            .arg(&arguments)
            .arg("--iidfile")
            .arg(&iid)
            .arg("--tag")
            .arg(tools_tag(root))
            .args(["--file", "Containerfile", "."]),
    )?;
    Ok(fs::read_to_string(iid)?.trim().to_owned())
}

/// Compiles the Key Vault .NET test program, which its client image takes compiled.
fn build_harness(context: &Path, suite: &Path) -> Result<(), Box<dyn Error>> {
    dotnet(
        suite,
        &suite.join("dotnet"),
        "",
        &context.join("dotnet"),
        "dotnet build --no-restore --output /output",
    )
}

/// Has the Graph test program write the test certificate authority that both Graph suites serve
/// their test issuer with: `root.pem`, `leaf.pem`, and `key.pem`, valid for a day.
fn make_certificates(context: &Path) -> Result<(), Box<dyn Error>> {
    let program = context.join(ROOT).join(CERTIFICATE_PROGRAM);
    dotnet(
        &program,
        &program,
        "",
        &context.join("fixture"),
        "dotnet run --no-restore -- --certificates /output",
    )
}

/// Restores the .NET project in the folder `project` of `tree` and runs `command` on it, in the SDK
/// image that the Containerfile in `suite` names. The project can use every file in `tree`. The
/// command writes to `/output`. `project` is a path in the Linux container, so it has `/` on every
/// host.
fn dotnet(
    suite: &Path,
    tree: &Path,
    project: &str,
    output: &Path,
    command: &str,
) -> Result<(), Box<dyn Error>> {
    let containerfile = fs::read_to_string(suite.join("Client.Containerfile"))?;
    let sdk = pinned_image(&containerfile, DOTNET_SDK)
        .ok_or("the Containerfile names no .NET SDK image")?;
    fs::create_dir_all(output)?;
    stream(&mut dotnet_run(
        ENGINE,
        &sdk,
        tree,
        project,
        None,
        Some(output),
        command,
    )?)
}

/// Builds an image and returns its ID. It takes no name, which a later build could move.
fn build_image(
    context: &Path,
    iid: &Path,
    containerfile: &str,
    arguments: &[&str],
) -> Result<String, Box<dyn Error>> {
    stream(
        Command::new(ENGINE)
            .current_dir(context)
            .args(["build", "--iidfile"])
            .arg(iid)
            .arg("--file")
            .arg(Path::new(ROOT).join(containerfile))
            .args(arguments)
            .arg("."),
    )?;
    Ok(fs::read_to_string(iid)?.trim().to_owned())
}

/// What the check gets: the suite file to run, and the tools image to approve, if any.
struct Prepared {
    suite: String,
    approval: Option<String>,
}

/// Names the images of this run in a suite file. For a suite with addresses, the tools image
/// is named by the digest that `digest` reads from the built image, and that same reference is
/// approved.
fn prepare(
    text: &str,
    tools: &str,
    images: &[(&str, String)],
    digest: impl FnOnce(&str) -> Result<String, Box<dyn Error>>,
) -> Result<Prepared, Box<dyn Error>> {
    let approval = if has_addresses(text)? {
        Some(format!("{TOOLS}@{}", digest(tools)?))
    } else {
        None
    };
    let mut named = vec![(TOOLS, approval.as_deref().unwrap_or(tools))];
    named.extend(images.iter().map(|(name, id)| (*name, id.as_str())));
    let suite = pin(text, &named)?;
    Ok(Prepared { suite, approval })
}

/// Runs the acceptance check on a copy of the suite file that names the exact images to run.
///
/// A suite with addresses runs its tools image with `NET_ADMIN`, and the check takes such an
/// image only by name and digest, and only when the operator approves it. The task approves the
/// image it built or was given.
fn check(
    root: &Path,
    work: &Path,
    suite: &Suite,
    product: &str,
    tools: &str,
    images: &[(&str, String)],
    report: &Path,
) -> Result<ExitCode, Box<dyn Error>> {
    let source = root.join(ROOT).join(suite.name);
    let text = fs::read_to_string(source.join("suite.toml"))?;
    let mut command = Command::new(cargo());
    command.current_dir(root).args([
        "run",
        "--locked",
        "--package",
        "factory-acceptance-check",
        "--bin",
        "acceptance",
        "--",
        "--control",
        "--image",
        product,
    ]);
    let prepared = prepare(&text, tools, images, |image| {
        let inspected = engine::output_ok(
            ENGINE,
            &["image", "inspect", "--format", "{{.Digest}}", image],
        )?;
        Ok(String::from_utf8(inspected.stdout)?.trim().to_owned())
    })?;
    if let Some(approved) = &prepared.approval {
        command.env(APPROVAL, approved);
    }
    let copy = work.join("suite");
    fs::create_dir_all(&copy)?;
    fs::copy(source.join("pack.json"), copy.join("pack.json"))?;
    // The check reads a suite's recording and rules beside its suite file.
    for name in [factory_exchanges::RECORDING, factory_exchanges::RULES] {
        if source.join(name).is_file() {
            fs::copy(source.join(name), copy.join(name))?;
        }
    }
    let file = copy.join("suite.toml");
    fs::write(&file, prepared.suite)?;
    command.arg("--suite").arg(file).arg("--report").arg(report);
    let status = command.stdin(Stdio::null()).status()?;
    Ok(ExitCode::from(exit_status(status.code())))
}

/// The check exits 0 when it accepts, 1 when it doesn't, and 2 when it couldn't run. A check that
/// a signal ended has no status, and the task fails.
fn exit_status(code: Option<i32>) -> u8 {
    code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1)
}

fn has_addresses(suite: &str) -> Result<bool, toml::de::Error> {
    let table: toml::Table = toml::from_str(suite)?;
    Ok(table
        .get("addresses")
        .and_then(toml::Value::as_array)
        .is_some_and(|addresses| !addresses.is_empty()))
}

/// Replaces each image name in a suite file with this run's image for it.
fn pin(suite: &str, images: &[(&str, &str)]) -> Result<String, String> {
    images
        .iter()
        .try_fold(suite.to_owned(), |text, (name, image)| {
            let name = format!("\"{name}\"");
            if text.contains(&name) {
                Ok(text.replace(&name, &format!("\"{image}\"")))
            } else {
                Err(format!("the suite file doesn't name {name}"))
            }
        })
}

/// Runs `command` with its output shown, and fails when it does.
fn stream(command: &mut Command) -> Result<(), Box<dyn Error>> {
    let status = command.stdin(Stdio::null()).status().map_err(|error| {
        format!(
            "could not start {}: {error}",
            command.get_program().display()
        )
    })?;
    if status.success() {
        Ok(())
    } else {
        let arguments: Vec<_> = command.get_args().map(OsStr::to_string_lossy).collect();
        Err(format!(
            "{} {} failed with {status}",
            command.get_program().display(),
            arguments.join(" ")
        )
        .into())
    }
}

/// Copies a directory, without the build output a local compile leaves in it.
fn copy_tree(source: &Path, target: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        if entry.file_type()?.is_dir() {
            if !["bin", "obj", "__pycache__"]
                .iter()
                .any(|built| name == *built)
            {
                copy_tree(&entry.path(), &target.join(name))?;
            }
        } else {
            fs::copy(entry.path(), target.join(name))?;
        }
    }
    Ok(())
}

mod azure;
mod dotnet;
#[path = "../../factory/checks/acceptance/src/reference.rs"]
mod reference;
#[cfg(test)]
mod tests;
