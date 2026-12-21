//! The pinned source rule: a link whose text names its target's repository
//! and a short commit, as `<repository>@<short commit>`, and whose target is a
//! GitHub `blob` or `tree` URL at a full commit, names the same commit in both.
//!
//! A reader checks the text and opens the URL, so the two have to agree. The
//! rule reads each line of a tracked Rust or Markdown file, including code
//! blocks, because a documentation comment and a page write the link the same
//! way. Text with another name before the `@`, such as a file or a version,
//! isn't such a label, so the rule skips it.

use std::path::Path;

use super::Finding;

/// The start of a link target that the rule reads, after the link's text.
const TARGET: &str = "](https://github.com/";

/// Whether the rule reads the file: Rust and Markdown.
pub(super) fn applies(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "rs" || extension == "md")
}

/// Checks each labeled link in the file.
pub(super) fn check(path: &str, text: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (index, line) in text.lines().enumerate() {
        for (at, _) in line.match_indices(TARGET) {
            let Some(pin) = pin(&line[..at], &line[at + TARGET.len()..]) else {
                continue;
            };
            findings.extend(
                pin.problem()
                    .map(|message| Finding::error(path, index + 1, message)),
            );
        }
    }
    findings
}

/// One labeled link to a file or a folder at a commit.
struct Pin<'l> {
    /// The repository in the link's text, with or without its owner.
    name: &'l str,
    /// The commit in the link's text, shortened.
    short: &'l str,
    /// The 40 hexadecimal digits of the commit in the URL.
    commit: &'l str,
}

impl Pin<'_> {
    fn problem(&self) -> Option<String> {
        let Self {
            name,
            short,
            commit,
        } = self;
        let expected = &commit[..short.len()];
        (!short.eq_ignore_ascii_case(expected)).then(|| {
            format!(
                "The link's text names commit {short}, and its URL names commit {expected}. Write {name}@{expected}, or link the commit that the text names."
            )
        })
    }
}

/// Reads the link whose text ends `before` and whose target, after
/// `https://github.com/`, starts `after`. Returns `None` for a link the rule
/// doesn't cover. The label is a word of the text, inside any emphasis or
/// code marks, whose name before the `@` is the URL's repository.
fn pin<'l>(before: &'l str, after: &'l str) -> Option<Pin<'l>> {
    let label = &before[before.rfind('[')? + 1..];
    let mut parts = after.splitn(4, '/');
    let (owner, repository, kind, rest) =
        (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let commit = rest
        .split(|c: char| !c.is_ascii_alphanumeric())
        .next()
        .unwrap_or_default();
    if !matches!(kind, "blob" | "tree") || commit.len() != 40 || !hexadecimal(commit) {
        return None;
    }
    label.split_whitespace().find_map(|word| {
        let (name, short) = word.trim_matches(['*', '_', '`']).split_once('@')?;
        let named = name.eq_ignore_ascii_case(repository)
            || name.split_once('/').is_some_and(|(named_owner, named)| {
                named_owner.eq_ignore_ascii_case(owner) && named.eq_ignore_ascii_case(repository)
            });
        (named && (7..=40).contains(&short.len()) && hexadecimal(short)).then_some(Pin {
            name,
            short,
            commit,
        })
    })
}

fn hexadecimal(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMIT: &str = "fa06e2af4f58983b56fcafb486e902eb36601b8d";

    /// A link with `label` as its text, built here so that this file holds no
    /// link that breaks the rule.
    fn link(label: &str, repository: &str, kind: &str, reference: &str) -> String {
        format!("//! See [{label}](https://github.com/{repository}/{kind}/{reference}/a/b.json).\n")
    }

    fn messages(text: &str) -> Vec<String> {
        check("src/lib.rs", text)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn a_label_that_matches_its_url_passes() {
        for (label, kind) in [
            ("specs@fa06e2af", "blob"),
            ("specs@fa06e2a", "tree"),
            ("Azure/specs@FA06E2AF", "blob"),
            ("`specs@fa06e2af4f58983b56fcafb486e902eb36601b8d`", "blob"),
        ] {
            let text = link(label, "Azure/specs", kind, COMMIT);
            assert_eq!(messages(&text), Vec::<String>::new(), "{label}");
        }
    }

    #[test]
    fn a_label_with_another_commit_fails() {
        let text = format!(
            "//! Line one.\n{}",
            link("specs@66d4f18b", "Azure/specs", "blob", COMMIT)
        );

        assert_eq!(
            messages(&text),
            [
                "error: src/lib.rs:2: The link's text names commit 66d4f18b, and its URL names commit fa06e2af. Write specs@fa06e2af, or link the commit that the text names."
            ]
        );
    }

    #[test]
    fn a_label_in_emphasis_or_after_other_words_is_read() {
        for label in [
            "**specs@0000000**",
            "see specs@0000000",
            "_Azure/specs@0000000_",
        ] {
            let found = messages(&link(label, "Azure/specs", "blob", COMMIT));
            assert_eq!(found.len(), 1, "{label}");
            assert!(found[0].contains("names commit 0000000"), "{found:?}");
        }
    }

    #[test]
    fn text_that_names_no_repository_is_skipped() {
        for label in [
            "main.bicep@0000000",
            "a/b.json@00000000",
            "v1.2@0000000",
            "sdk@00000000",
            "Contoso/specs@00000000",
        ] {
            let text = link(label, "Azure/specs", "blob", COMMIT);
            assert_eq!(messages(&text), Vec::<String>::new(), "{label}");
        }
    }

    #[test]
    fn other_links_are_skipped() {
        let texts = [
            // A branch or a tag isn't a full commit.
            link("specs@66d4f18b", "Azure/specs", "blob", "main"),
            link("specs@66d4f18b", "Azure/specs", "blob", "v1.2.3"),
            // A commit page isn't a file or a folder.
            link("specs@66d4f18b", "Azure/specs", "commit", COMMIT),
            // The text isn't a repository and a commit.
            link("2022-12-01", "Azure/specs", "blob", COMMIT),
            link("dev@example", "Azure/specs", "blob", COMMIT),
            link("specs@66d4", "Azure/specs", "blob", COMMIT),
        ];

        for text in texts {
            assert_eq!(messages(&text), Vec::<String>::new(), "{text}");
        }
    }

    #[test]
    fn each_link_on_a_line_is_checked() {
        let one = link("specs@fa06e2af", "Azure/specs", "blob", COMMIT);
        let two = link("specs@00000000", "Azure/specs", "blob", COMMIT);
        let text = format!("{} {}", one.trim_end(), two);

        assert_eq!(check("docs/page.md", &text).len(), 1);
    }

    #[test]
    fn the_rule_reads_rust_and_markdown() {
        for path in ["src/lib.rs", "docs/page.md", "tests/fixtures/page.md"] {
            assert!(applies(path), "{path}");
        }
        for path in ["Cargo.toml", "docs/services/services.yaml", "rs"] {
            assert!(!applies(path), "{path}");
        }
    }
}
