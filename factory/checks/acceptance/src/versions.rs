//! Confirms that each client image holds the released versions the suite declares.

use std::collections::BTreeMap;

use crate::engine::{Run, output};
use crate::suite::Client;

/// Runs the client's `version_command` in its image with no network, stopping it after
/// `timeout` seconds, and returns a reason for each declared version the image doesn't hold.
///
/// The command runs in place of the image's entry point, followed by each name in `versions`.
/// It prints one line for each name, in the same order: the version installed in the image.
pub fn verify(
    run: &mut Run,
    client: &Client,
    image: &str,
    timeout: &str,
) -> Result<Vec<String>, String> {
    let Some((program, args)) = client.version_command.split_first() else {
        return Ok(Vec::new());
    };
    let role = format!("version-{}", client.name);
    let mut command = run.container(&role, "none", &client.env)?;
    command
        .args(["--timeout", timeout, "--entrypoint", program, image])
        .args(args);
    let printed = output(command.args(client.versions.keys()))?;
    Ok(compare(&client.name, &client.versions, &printed))
}

/// Compares the declared versions with the version command's output, one line per name in the
/// declared order, and returns a reason for each difference.
pub fn compare(client: &str, declared: &BTreeMap<String, String>, printed: &str) -> Vec<String> {
    let lines: Vec<&str> = printed.lines().map(str::trim).collect();
    if lines.len() != declared.len() {
        return vec![format!(
            "the version command of client {client} printed {} lines, and the suite declares {} versions, one line each",
            lines.len(),
            declared.len()
        )];
    }
    declared
        .iter()
        .zip(lines)
        .filter(|((_, want), got)| want != got)
        .map(|((name, want), got)| {
            format!("client {client} has {name} {got} installed, but the suite declares {want}")
        })
        .collect()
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
    fn matching_versions_give_no_reason() {
        let none: [String; 0] = [];
        assert_eq!(compare("runner", &declared(), "1.32.0\n3.12.16\n"), none);
        assert_eq!(compare("runner", &BTreeMap::new(), ""), none);
    }

    #[test]
    fn a_different_installed_version_is_a_reason() {
        assert_eq!(
            compare("runner", &declared(), "1.32.0\r\n3.12.9\r\n"),
            ["client runner has python 3.12.9 installed, but the suite declares 3.12.16"]
        );
    }

    #[test]
    fn a_missing_or_extra_line_is_a_reason() {
        assert_eq!(
            compare("runner", &declared(), "3.12.16"),
            [
                "the version command of client runner printed 1 lines, and the suite declares 2 versions, one line each"
            ]
        );
        assert_eq!(
            compare("runner", &declared(), "1.32.0\n3.12.16\nextra"),
            [
                "the version command of client runner printed 3 lines, and the suite declares 2 versions, one line each"
            ]
        );
    }
}
