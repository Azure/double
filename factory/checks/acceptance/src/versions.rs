//! Confirms that each client image holds the released versions the suite declares.

use std::collections::BTreeMap;

use crate::engine::{Run, output};
use crate::suite::Client;

/// Runs the client's `version_command` in its image with no network, stopping it after
/// `timeout` seconds, and returns the observed releases or the reasons verification failed.
///
/// The command runs in place of the image's entry point, followed by each name in `versions`.
/// It prints one line for each name, in the same order: the version installed in the image.
pub fn verify(
    run: &mut Run,
    client: &Client,
    image: &str,
    timeout: &str,
) -> Result<BTreeMap<String, String>, Vec<String>> {
    let Some((program, args)) = client.version_command.split_first() else {
        return Ok(BTreeMap::new());
    };
    let failed = |error| {
        vec![format!(
            "the version command of client {} failed: {error}",
            client.name
        )]
    };
    let role = format!("version-{}", client.name);
    let mut command = run.container(&role, "none", &client.env).map_err(failed)?;
    command
        .args(["--timeout", timeout, "--entrypoint", program, image])
        .args(args);
    let printed = output(command.args(client.versions.keys())).map_err(failed)?;
    compare(&client.name, &client.versions, &printed)
}

/// Compares the declared versions with the version command's output, one line per name in the
/// declared order. Only an exact match yields observed releases.
fn compare(
    client: &str,
    declared: &BTreeMap<String, String>,
    printed: &str,
) -> Result<BTreeMap<String, String>, Vec<String>> {
    let lines: Vec<&str> = printed.lines().map(str::trim).collect();
    if lines.len() != declared.len() {
        return Err(vec![format!(
            "the version command of client {client} printed {} lines, and the suite declares {} versions, one line each",
            lines.len(),
            declared.len()
        )]);
    }
    let mismatched: Vec<_> = declared
        .iter()
        .zip(lines.iter().copied())
        .filter(|((_, want), got)| want.as_str() != *got)
        .map(|((name, want), got)| {
            format!("client {client} has {name} {got} installed, but the suite declares {want}")
        })
        .collect();
    if !mismatched.is_empty() {
        return Err(mismatched);
    }
    Ok(declared
        .keys()
        .cloned()
        .zip(lines.into_iter().map(str::to_owned))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declared() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("azure-core".to_owned(), "1.32.0".to_owned()),
            ("python".to_owned(), "3.12.16".to_owned()),
        ])
    }

    #[test]
    fn matching_versions_yield_the_observed_releases() {
        assert_eq!(
            compare("runner", &declared(), "1.32.0\n3.12.16\n").unwrap(),
            declared()
        );
        assert!(compare("runner", &BTreeMap::new(), "").unwrap().is_empty());
    }

    #[test]
    fn a_different_installed_version_is_a_reason() {
        assert_eq!(
            compare("runner", &declared(), "1.32.0\r\n3.12.9\r\n").unwrap_err(),
            ["client runner has python 3.12.9 installed, but the suite declares 3.12.16"]
        );
    }

    #[test]
    fn a_missing_or_extra_line_is_a_reason() {
        assert_eq!(
            compare("runner", &declared(), "3.12.16").unwrap_err(),
            [
                "the version command of client runner printed 1 lines, and the suite declares 2 versions, one line each"
            ]
        );
        assert_eq!(
            compare("runner", &declared(), "1.32.0\n3.12.16\nextra").unwrap_err(),
            [
                "the version command of client runner printed 3 lines, and the suite declares 2 versions, one line each"
            ]
        );
    }
}
