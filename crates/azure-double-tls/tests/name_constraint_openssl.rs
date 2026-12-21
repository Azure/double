//! Checks the installation root's name constraints with OpenSSL, the verifier .NET uses on
//! Linux.
//!
//! The test needs the `openssl` command on `PATH` and fails when it is missing. Run it with
//! `cargo test --locked -p azure-double-tls --features engine --test name_constraint_openssl`.
//! It runs only on Unix systems, where OpenSSL is the verifier that reads these files and
//! the `openssl` command is part of the system.

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_cloud::KEY_VAULT_WILDCARD;
use azure_double_tls::{InstallationRoot, ROOT_FILE_NAME};

/// Creates a root in an empty directory. OpenSSL checks certificates against the host clock, so
/// the root's validity starts from it too.
fn root_in(test: &str) -> (PathBuf, InstallationRoot) {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("openssl-{test}"));
    if directory.exists() {
        fs::remove_dir_all(&directory).expect("the old test directory is removable");
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "OpenSSL checks validity against the host clock"
    )]
    let now = SystemTime::now();
    let root = InstallationRoot::load_or_create(&directory, now).expect("the root is created");
    (directory, root)
}

fn openssl(directory: &Path, arguments: &[&str]) -> Output {
    Command::new("openssl")
        .args(arguments)
        .current_dir(directory)
        .output()
        .unwrap_or_else(|error| panic!("could not start openssl; put OpenSSL on PATH: {error}"))
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Signs a certificate for `name` and `extended_key_usage` with the root's key, the way any tool
/// that holds the key could, without the root's own checks.
fn sign_with_root_key(directory: &Path, name: &str, extended_key_usage: &str) -> String {
    let request = openssl(
        directory,
        &[
            "req",
            "-new",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-nodes",
            "-keyout",
            "leaf-key.pem",
            "-subj",
            &format!("/CN={name}"),
            "-out",
            "leaf.csr",
        ],
    );
    assert!(request.status.success(), "{}", text(&request));
    fs::write(
        directory.join("leaf.ext"),
        format!(
            "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\n\
             extendedKeyUsage={extended_key_usage}\nsubjectAltName=DNS:{name}\n"
        ),
    )
    .expect("the extensions file is writable");
    let leaf = format!("{name}.pem");
    let signed = openssl(
        directory,
        &[
            "x509",
            "-req",
            "-in",
            "leaf.csr",
            "-CA",
            ROOT_FILE_NAME,
            "-CAkey",
            ROOT_FILE_NAME,
            "-set_serial",
            "7",
            "-days",
            "1",
            "-extfile",
            "leaf.ext",
            "-out",
            &leaf,
        ],
    );
    assert!(signed.status.success(), "{}", text(&signed));
    leaf
}

fn verify(directory: &Path, leaf: &str, extra: &[&str]) -> Output {
    verify_for(directory, leaf, "sslserver", extra)
}

fn verify_for(directory: &Path, leaf: &str, purpose: &str, extra: &[&str]) -> Output {
    let mut arguments = vec!["verify", "-CAfile", ROOT_FILE_NAME, "-purpose", purpose];
    arguments.extend_from_slice(extra);
    arguments.push(leaf);
    openssl(directory, &arguments)
}

#[test]
fn openssl_rejects_a_root_signed_leaf_for_a_name_outside_the_constraints() {
    let (directory, _root) = root_in("outside");
    let leaf = sign_with_root_key(&directory, "graph.microsoft.com", "serverAuth");
    let verified = verify(&directory, &leaf, &[]);
    let output = text(&verified);
    assert!(!verified.status.success(), "{output}");
    assert!(output.contains("permitted subtree violation"), "{output}");
}

#[test]
fn openssl_accepts_a_root_signed_leaf_for_localhost() {
    let (directory, _root) = root_in("inside");
    let leaf = sign_with_root_key(&directory, "localhost", "serverAuth");
    let verified = verify(&directory, &leaf, &["-verify_hostname", "localhost"]);
    assert!(verified.status.success(), "{}", text(&verified));
}

/// The root's extended key usage permits only TLS server authentication, so OpenSSL refuses the
/// root, at depth 1, for a certificate its key signs for another use, such as signing email.
#[test]
fn openssl_refuses_the_root_for_a_leaf_that_signs_email() {
    let (directory, _root) = root_in("email");
    let leaf = sign_with_root_key(&directory, "localhost", "emailProtection");
    let verified = verify_for(&directory, &leaf, "smimesign", &[]);
    let output = text(&verified);
    assert!(!verified.status.success(), "{output}");
    // Error 26 is X509_V_ERR_INVALID_PURPOSE. Its text differs between OpenSSL releases.
    assert!(output.contains("error 26 at 1 depth lookup"), "{output}");
}

/// The root's `localhost` constraint covers the leaf's `*.vault.azure-double.localhost` name, so
/// OpenSSL accepts the leaf for a vault's host name, as it does for `localhost` and the loopback
/// addresses.
#[test]
fn openssl_accepts_the_key_vault_leaf_for_localhost_vaults_and_loopback() {
    let (directory, root) = root_in("authority");
    #[expect(
        clippy::disallowed_methods,
        reason = "OpenSSL checks validity against the host clock"
    )]
    let now = SystemTime::now();
    let leaf = root.issue_leaf([KEY_VAULT_WILDCARD], now).unwrap();
    fs::write(directory.join("authority.der"), leaf.cert[0].as_ref()).unwrap();
    let converted = openssl(
        &directory,
        &[
            "x509",
            "-inform",
            "DER",
            "-in",
            "authority.der",
            "-out",
            "authority.pem",
        ],
    );
    assert!(converted.status.success(), "{}", text(&converted));
    for check in [
        ["-verify_hostname", "localhost"],
        ["-verify_hostname", "contoso.vault.azure-double.localhost"],
        ["-verify_ip", "127.0.0.1"],
        ["-verify_ip", "::1"],
    ] {
        let verified = verify(&directory, "authority.pem", &check);
        assert!(verified.status.success(), "{check:?}: {}", text(&verified));
    }
    // A wildcard covers exactly one label, so the leaf doesn't certify a name two labels below
    // vault.azure-double.localhost.
    let deeper = verify(
        &directory,
        "authority.pem",
        &["-verify_hostname", "a.contoso.vault.azure-double.localhost"],
    );
    assert!(!deeper.status.success(), "{}", text(&deeper));
    assert!(
        text(&deeper).contains("hostname mismatch"),
        "{}",
        text(&deeper)
    );
}

/// The text form of a certificate's fields, one trimmed line each, as `openssl x509 -text` prints
/// them. `-nameopt oneline` fixes the name format, and the subject and issuer lines lose the spaces
/// around `=` and after `,`, which differ between OpenSSL versions.
fn fields(directory: &Path, arguments: &[&str]) -> String {
    let mut all = vec!["x509", "-noout", "-text", "-nameopt", "oneline"];
    all.extend_from_slice(arguments);
    let printed = openssl(directory, &all);
    assert!(printed.status.success(), "{}", text(&printed));
    String::from_utf8_lossy(&printed.stdout)
        .lines()
        .map(str::trim)
        .map(|line| {
            if line.starts_with("Subject: ") || line.starts_with("Issuer: ") {
                line.replace(" = ", "=").replace(", ", ",")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn openssl_reads_the_root_and_leaf_fields() {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("openssl-fields");
    if directory.exists() {
        fs::remove_dir_all(&directory).expect("the old test directory is removable");
    }
    // 2027-01-15 08:00:00 UTC. Printing fields checks no validity, so the time is fixed.
    let now = UNIX_EPOCH + Duration::from_hours(500_000);
    let root = InstallationRoot::load_or_create(&directory, now).unwrap();

    let printed = fields(&directory, &["-in", ROOT_FILE_NAME]);
    for expected in [
        "Signature Algorithm: ecdsa-with-SHA256",
        "Not Before: Jan 15 07:00:00 2027 GMT\nNot After : Jan 12 08:00:00 2037 GMT",
        "Public Key Algorithm: id-ecPublicKey",
        "NIST CURVE: P-256",
        "X509v3 Key Usage: critical\nCertificate Sign, CRL Sign",
        "X509v3 Name Constraints: critical\nPermitted:\nDNS:localhost\nIP:127.0.0.0/255.0.0.0\n\
         IP:0:0:0:0:0:0:0:1/FFFF:FFFF:FFFF:FFFF:FFFF:FFFF:FFFF:FFFF\nX509v3",
        "X509v3 Basic Constraints: critical\nCA:TRUE, pathlen:0",
        "X509v3 Extended Key Usage:\nTLS Web Server Authentication",
    ] {
        assert!(printed.contains(expected), "{expected}\n---\n{printed}");
    }
    let subject = printed
        .lines()
        .find_map(|line| line.strip_prefix("Subject: "))
        .expect("the root has a subject");
    assert!(
        subject.starts_with("O=Azure Double,CN=Azure Double Local Root "),
        "{subject}"
    );
    let issuer = format!("Issuer: {subject}");
    assert!(printed.contains(&issuer), "{printed}");

    let leaf = root.issue_leaf([KEY_VAULT_WILDCARD], now).unwrap();
    fs::write(directory.join("authority.der"), leaf.cert[0].as_ref()).unwrap();
    let printed = fields(&directory, &["-inform", "DER", "-in", "authority.der"]);
    for expected in [
        issuer.as_str(),
        "Not Before: Jan 15 07:00:00 2027 GMT\nNot After : Feb 16 08:00:00 2028 GMT",
        "Subject: CN=localhost",
        "NIST CURVE: P-256",
        "X509v3 Subject Alternative Name:\nDNS:localhost, IP Address:127.0.0.1, IP Address:0:0:0:0:0:0:0:1, \
         DNS:*.vault.azure-double.localhost",
        "X509v3 Key Usage: critical\nDigital Signature",
        "X509v3 Extended Key Usage:\nTLS Web Server Authentication",
        "X509v3 Basic Constraints: critical\nCA:FALSE",
        "X509v3 Authority Key Identifier:",
    ] {
        assert!(printed.contains(expected), "{expected}\n---\n{printed}");
    }
}
