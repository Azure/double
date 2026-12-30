//! The pull request link rule: a documentation page states the fact that a pull request stood for
//! instead of linking to it. A changelog or a release notes file links to pull requests on
//! purpose, so the rule never reads one, wherever it lives and however it is named.

use super::Finding;

/// The folders whose files are changelogs or release notes.
const FOLDERS: [&str; 3] = ["releases", "release-notes", "changelog"];

/// The words in a file name that mark a changelog or release notes.
const WORDS: [&str; 3] = ["changes", "releases", "changelog"];

/// The names that mark a changelog only as a file's whole name, such as NEWS.md.
const WHOLE: [&str; 2] = ["news", "history"];

/// The names written as one word or as several, with their separators removed.
const JOINED: [&str; 3] = ["changelog", "releasenotes", "whatsnew"];

/// Whether `path` is a changelog or release notes, wherever it lives and however it is named. These
/// link to pull requests on purpose.
fn is_changelog(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let mut parts: Vec<&str> = lower.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let words: Vec<&str> = stem
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let joined: String = words.concat();
    parts.iter().any(|part| FOLDERS.contains(part))
        || WHOLE.contains(&stem)
        || words.iter().any(|word| WORDS.contains(word))
        || JOINED.iter().any(|name| joined.contains(name))
}

/// What the rule reads of a tracked path.
pub(super) fn applies(path: &str) -> bool {
    super::wording::applies(path) && !is_changelog(path)
}

/// A finding for each line of the Markdown file `text` that links to a pull request, in this or
/// another repository, by an absolute or a relative link.
pub(super) fn check(path: &str, text: &str) -> Vec<Finding> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| links_to_pull_request(line))
        .map(|(index, _)| {
            Finding::error(
                path,
                index + 1,
                "This line links to a pull request. State the fact the pull request stood for, such as what was run, when, and the result. Only a changelog or release notes link to pull requests.",
            )
        })
        .collect()
}

fn links_to_pull_request(line: &str) -> bool {
    line.match_indices("/pull/").any(|(index, marker)| {
        line[index + marker.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(path: &str, text: &str) -> Vec<String> {
        if !applies(path) {
            return Vec::new();
        }
        check(path, text).iter().map(ToString::to_string).collect()
    }

    const LINKS: &str = "# Notes\n\nFixed in [#12](https://github.com/Azure/double/pull/12).\nThanks to @newcomer for their first pull request, see ../../pull/13 too.\n";

    #[test]
    fn a_page_that_links_to_a_pull_request_fails_on_that_line() {
        let text =
            "# Design\n\nIt works, as in [a run](https://github.com/Azure/double/pull/546).\n";
        let found = messages("docs/design/principles.md", text);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("docs/design/principles.md:3:"),
            "{found:?}"
        );
        assert!(found[0].contains("pull request"), "{found:?}");
    }

    #[test]
    fn a_relative_pull_request_link_and_a_link_in_another_repository_fail() {
        let text = "See [it](../../pull/123).\n\nSee [it](https://github.com/dotnet/runtime/pull/123076).\n";
        let found = messages("docs/start.md", text);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("docs/start.md:1:"), "{found:?}");
        assert!(found[1].contains("docs/start.md:3:"), "{found:?}");
    }

    #[test]
    fn a_link_to_an_issue_or_a_bare_reference_passes() {
        let text = "[#12](https://github.com/Azure/double/issues/12) tracks it, as does #13.\n";
        assert_eq!(messages("docs/start.md", text), Vec::<String>::new());
    }

    #[test]
    fn changelogs_and_release_notes_pass_wherever_they_live() {
        for path in [
            "CHANGELOG.md",
            "docs/CHANGELOG.md",
            "docs/changelog.md",
            "docs/change-log.md",
            "docs/changes.md",
            "docs/release-notes.md",
            "docs/Release_Notes.md",
            "docs/ReleaseNotes.md",
            "docs/releases/1.2.0.md",
            "docs/release-notes/1.2.0.md",
            "docs/services/event-hubs/CHANGELOG.md",
            "docs/services/event-hubs/README-changelog.md",
            "docs/v2/whats-new/changelog/2026.md",
            "NEWS.md",
            "docs/HISTORY.md",
        ] {
            assert_eq!(messages(path, LINKS), Vec::<String>::new(), "{path}");
        }
    }

    #[test]
    fn pages_that_only_resemble_a_changelog_name_still_fail() {
        for path in [
            "docs/exchanges.md",
            "docs/release-process.md",
            "docs/README.md",
            "docs/factory-history.md",
            "docs/news-feed.md",
        ] {
            assert_eq!(messages(path, LINKS).len(), 2, "{path}");
        }
    }
}
