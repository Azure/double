//! Runs `cargo xtask acceptance-suite` with a stand-in `podman` that logs each call, so no test
//! needs an engine. The stand-in refuses to build the product image, which ends each run after the
//! tools image is settled.
#![cfg(unix)]
#[path = "support/scratch.rs"]
mod scratch;
use scratch::Scratch;
#[path = "support/executable.rs"]
mod executable;

use std::fs;
use std::process::{Command, Output};

/// The name CI gives the tools image that its suite jobs share.
const SHARED: &str = "localhost/acceptance-check-tools:ci";

/// Runs the Service Bus Python suite with `args` and returns its output and the calls to `podman`.
/// The stand-in has only the image [`SHARED`].
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn run(name: &str, args: &[&str]) -> (Output, Vec<String>) {
    let scratch = Scratch::new("acceptance-suite", name);
    let bin = scratch.path("bin");
    fs::create_dir(&bin).expect("the stand-in folder is created");
    let calls = scratch.path("calls");
    executable::write_executable(
        &bin.join("podman"),
        &format!(
            "#!/bin/sh\n\
             echo \"$*\" >> '{calls}'\n\
             case \"$*\" in\n\
             'image inspect --format {{{{.Id}}}} {SHARED}') echo 0123abcd ;;\n\
             'image inspect '*) echo 'image not known' >&2; exit 125 ;;\n\
             'tag '*) ;;\n\
             *acceptance-check-tools*)\n\
               while [ \"$1\" != --iidfile ]; do shift; done\n\
               echo sha256:built > \"$2\" ;;\n\
             *) exit 125 ;;\n\
             esac\n",
            calls = calls.display()
        ),
    );
    let product = scratch.path("azure-double");
    fs::write(&product, "").expect("the product is written");
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["acceptance-suite", "service-bus/python", "--executable"])
        .arg(&product)
        .args(args)
        .env(
            "PATH",
            format!(
                "{}:{}",
                bin.display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .output()
        .expect("xtask runs");
    let calls = fs::read_to_string(&calls)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    (output, calls)
}

fn is_product_build(call: &str) -> bool {
    call.starts_with("build ") && call.contains("service-bus/Product.Containerfile")
}

/// The check takes the image of a suite with addresses by the checkout's own tag, so a given image
/// gets that tag too. Its ID gets the algorithm that a build's ID has.
#[test]
fn a_given_tools_image_is_tagged_and_not_built() {
    let (_, calls) = run("given", &["--tools-image", SHARED]);
    assert_eq!(calls.len(), 3, "{calls:#?}");
    assert_eq!(
        calls[0],
        format!("image inspect --format {{{{.Id}}}} {SHARED}")
    );
    assert!(
        calls[1].starts_with("tag sha256:0123abcd localhost/acceptance-check-tools:"),
        "{calls:#?}"
    );
    assert!(is_product_build(&calls[2]), "{calls:#?}");
}

#[test]
fn without_a_tools_image_the_task_builds_one() {
    let (_, calls) = run("built", &[]);
    assert_eq!(calls.len(), 2, "{calls:#?}");
    assert!(
        calls[0].starts_with("build --build-arg-file ")
            && calls[0].contains(" --tag localhost/acceptance-check-tools:"),
        "{calls:#?}"
    );
    assert!(is_product_build(&calls[1]), "{calls:#?}");
}

/// A missing image isn't built or pulled instead, because the caller asked for that one.
#[test]
fn a_tools_image_that_podman_does_not_have_stops_the_run() {
    let missing = "localhost/acceptance-check-tools:missing";
    let (output, calls) = run("missing", &["--tools-image", missing]);
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains(missing) && error.contains("image not known"),
        "{error}"
    );
    assert_eq!(calls.len(), 1, "{calls:#?}");
}
