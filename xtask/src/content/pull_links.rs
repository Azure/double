//! The pull request link rule: a Markdown page states the fact that a pull request of this
//! repository stood for instead of linking to it.

use std::path::Path;

use azure_double_markdown as markdown;

use super::{Finding, links};

/// What the rule reads of a tracked path: every Markdown file outside a `fixtures` folder.
pub(super) fn applies(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "md")
        && !path.split('/').any(|part| part == "fixtures")
}

/// The finding on a line that links to a pull request of this repository.
const MESSAGE: &str = "This line links to a pull request of this repository. State the fact the pull request stood for, such as what was run, when, and the result. A link to an issue, or to a pull request in another repository, can be cited as a source.";

/// A finding for each line of the Markdown file `text` that links to a pull request of this
/// repository, by an absolute or a relative link. The rule reads lines as the link rule
/// does, so code blocks, inline code, and HTML comments hold no link, and it skips each
/// generated block between `<!-- name:start -->` and `<!-- name:end -->`, such as a coverage
/// matrix.
pub(super) fn check(path: &str, text: &str) -> Vec<Finding> {
    let mut comment = false;
    let mut generated: Option<String> = None;
    markdown::outside_code(text)
        .into_iter()
        .filter_map(|(number, line)| {
            let marker = line.trim();
            if let Some(name) = &generated {
                if marker == format!("<!-- {name}:end -->") {
                    generated = None;
                }
                return None;
            }
            if let Some(name) = marker
                .strip_prefix("<!-- ")
                .and_then(|rest| rest.strip_suffix(":start -->"))
            {
                generated = Some(name.to_string());
                return None;
            }
            let prose = links::without_comments(&markdown::without_code(line), &mut comment);
            links_to_pull_request(&prose).then(|| Finding::error(path, number, MESSAGE))
        })
        .collect()
}

/// Whether a line of prose links to a pull request: a link's target names one, or a bare GitHub
/// URL does.
fn links_to_pull_request(prose: &str) -> bool {
    links::targets(prose)
        .iter()
        .any(|target| names_pull_request(target))
        || bare_urls(prose).any(github_pull_request)
}

/// Whether a link target names a pull request: a GitHub pull request URL, or a relative path with
/// a whole `pull` segment followed by a number, such as `../../pull/123`. Another host's
/// `/pull/123` is no pull request.
fn names_pull_request(target: &str) -> bool {
    if links::external(target) {
        github_pull_request(target)
    } else {
        pull_segment(target)
    }
}

/// Whether a path, without its query and fragment, holds a `pull` segment followed by a segment
/// of digits.
fn pull_segment(path: &str) -> bool {
    let path = path.split(['#', '?']).next().unwrap_or_default();
    let segments: Vec<&str> = path.split('/').collect();
    segments.windows(2).any(|pair| {
        pair[0] == "pull" && !pair[1].is_empty() && pair[1].chars().all(|c| c.is_ascii_digit())
    })
}

/// Whether `url` is a pull request of this repository on GitHub: its path is `Azure/double`, in
/// any letter case, then `pull` and a number, as in `https://github.com/Azure/double/pull/12`.
/// Another repository's pull request is a source citation, and a file whose path holds `/pull/12`
/// is no pull request.
fn github_pull_request(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let path = ["https://", "http://", "//"]
        .iter()
        .find_map(|scheme| lower.strip_prefix(scheme))
        .and_then(|rest| {
            rest.strip_prefix("github.com/")
                .or_else(|| rest.strip_prefix("www.github.com/"))
        });
    path.is_some_and(|path| {
        let path = path.split(['#', '?']).next().unwrap_or_default();
        let segments: Vec<&str> = path.split('/').collect();
        segments.len() >= 4
            && segments[0] == "azure"
            && segments[1] == "double"
            && segments[2] == "pull"
            && !segments[3].is_empty()
            && segments[3].chars().all(|c| c.is_ascii_digit())
    })
}

/// Each bare GitHub URL in a line of prose, such as an autolink or a URL in the text, without
/// the punctuation that ends a sentence. The host matches in any case.
fn bare_urls(prose: &str) -> impl Iterator<Item = &str> {
    // Lowercasing keeps every byte offset, so the offsets found in `lower` slice `prose`.
    let lower = prose.to_ascii_lowercase();
    let starts: Vec<usize> = lower
        .match_indices("github.com/")
        .map(|(at, _)| at)
        .collect();
    starts.into_iter().map(move |at| {
        let start = prose[..at]
            .char_indices()
            .rev()
            .find(|&(_, c)| c.is_whitespace() || "<([".contains(c))
            .map_or(0, |(index, c)| index + c.len_utf8());
        let end = prose[at..]
            .find(|c: char| c.is_whitespace() || ")>]".contains(c))
            .map_or(prose.len(), |index| at + index);
        prose[start..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '"'])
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

    const LINKS: &str = "# Notes\n\nFixed in [#12](https://github.com/Azure/double/pull/12).\nThanks to @newcomer for their first pull request, see [the other](../../pull/13) too.\n";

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
    fn a_relative_pull_request_link_fails_and_another_repository_s_passes() {
        let text = "See [it](../../pull/123).\n\nSee [it](https://github.com/dotnet/runtime/pull/123076).\n\nSee [it](https://github.com/AZURE/Double/pull/9).\n";
        let found = messages("docs/start.md", text);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("docs/start.md:1:"), "{found:?}");
        assert!(found[1].contains("docs/start.md:5:"), "{found:?}");
    }

    #[test]
    fn a_relative_link_without_a_leading_dot_fails() {
        let found = messages("docs/start.md", "See [PR](pull/123).\n");
        assert_eq!(found.len(), 1, "{found:?}");
    }

    #[test]
    fn code_and_another_host_s_pull_path_pass() {
        let text = "Run `curl https://github.com/Azure/double/pull/123` or read `/pull/123`.\n\n```\nhttps://github.com/Azure/double/pull/7\n```\n\nSee [the file](https://example.com/pull/123.json) and https://example.com/pull/5.\n";
        assert_eq!(messages("docs/start.md", text), Vec::<String>::new());
    }

    #[test]
    fn a_mixed_case_host_fails_and_a_file_path_with_pull_passes() {
        let text = "See <https://GITHUB.COM/Azure/double/pull/123>.\n\nRead [the file](https://github.com/Azure/double/blob/main/pull/123/notes.md).\n";
        let found = messages("docs/start.md", text);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("docs/start.md:1:"), "{found:?}");
    }

    #[test]
    fn a_bare_pull_request_url_of_this_repository_fails_and_another_s_passes() {
        let text = "Measured in https://github.com/Azure/double/pull/990.\n\nSee <https://github.com/dotnet/runtime/pull/123076>.\n";
        let found = messages("docs/start.md", text);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("docs/start.md:1:"), "{found:?}");
    }

    #[test]
    fn a_link_to_an_issue_or_a_bare_reference_passes() {
        let text = "[#12](https://github.com/Azure/double/issues/12) tracks it, as does #13.\n";
        assert_eq!(messages("docs/start.md", text), Vec::<String>::new());
    }

    #[test]
    fn a_generated_block_passes_and_prose_after_it_fails() {
        let text = "<!-- coverage-matrix:start -->\n| Case | Sources: [run](https://github.com/Azure/double/pull/1002) |\n<!-- coverage-matrix:end -->\n\nSee [it](https://github.com/Azure/double/pull/1002).\n";
        let found = messages("docs/services/service-bus/README.md", text);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("README.md:5:"), "{found:?}");
    }

    #[test]
    fn every_markdown_file_is_read_and_fixtures_and_other_files_are_not() {
        for path in ["CHANGELOG.md", "factory/prompts/notes.md", "docs/start.md"] {
            assert!(applies(path), "{path}");
        }
        for path in [
            "xtask/tests/fixtures/page.md",
            "docs/start.txt",
            "src/lib.rs",
        ] {
            assert!(!applies(path), "{path}");
        }
    }
}
