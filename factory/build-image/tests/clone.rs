//! The clone the check copies into the Linux build image has the line endings Linux expects,
//! whatever the host's Git settings.

use std::fs;
use std::path::Path;
use std::process::{self, Command};

use factory_build_image::{clone, output};

/// On a host whose Git checks text out with CRLF, as Git for Windows does, a text file in the
/// clone keeps LF, a file whose `.gitattributes` rule asks for CRLF still gets it, and a binary
/// file is copied as committed.
#[test]
fn the_clone_has_lf_line_endings_on_a_host_that_checks_out_crlf() {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("clone-eol-{}", process::id()));
    let _ = fs::remove_dir_all(&base);
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let host = base.join("host.gitconfig");
    fs::write(&host, "[core]\n\teol = crlf\n\tautocrlf = true\n").unwrap();
    let git = |args: &[&str]| {
        output(
            Command::new("git")
                .env("GIT_CONFIG_GLOBAL", &host)
                .current_dir(&root)
                .args(args),
        )
        .unwrap();
    };
    git(&["init", "--quiet"]);
    fs::write(
        root.join(".gitattributes"),
        "* text=auto\n*.cmd text eol=crlf\n*.bin binary\n",
    )
    .unwrap();
    fs::write(root.join("scope.json"), "{\n  \"service\": 1\n}\n").unwrap();
    fs::write(root.join("run.cmd"), "echo one\necho two\n").unwrap();
    fs::write(root.join("blob.bin"), b"a\r\nb\n").unwrap();
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=test",
        "-c",
        "user.email=test@example.test",
        "commit",
        "--quiet",
        "-m",
        "files",
    ]);

    let checkout = base.join("checkout");
    output(clone(&root, &checkout).env("GIT_CONFIG_GLOBAL", &host)).unwrap();
    let read = |name: &str| fs::read(checkout.join(name)).unwrap();
    let (json, cmd, bin) = (read("scope.json"), read("run.cmd"), read("blob.bin"));
    let _ = fs::remove_dir_all(&base);

    assert_eq!(json, b"{\n  \"service\": 1\n}\n", "a text file keeps LF");
    assert_eq!(
        cmd, b"echo one\r\necho two\r\n",
        "an explicit eol rule still applies"
    );
    assert_eq!(bin, b"a\r\nb\n", "a binary file is unchanged");
}
