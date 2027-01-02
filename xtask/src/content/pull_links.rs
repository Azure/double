//! The pull request link rule: a Markdown page states the fact that a pull request of this
//! repository stood for instead of linking to it. Changelogs and release notes link to pull
//! requests on purpose, so the rule skips them based on the file or folder name.

use std::path::Path;

use azure_double_markdown as markdown;

use super::{Finding, links};

/// The names, with separators removed, of a changelog or release notes, as a file's name, a run
/// of whole words in it, or a folder above it.
const NAMES: [&str; 8] = [
    "changelog",
    "changelogs",
    "changes",
    "releasenote",
    "releasenotes",
    "whatsnew",
    "news",
    "history",
];

/// The names that mark a changelog only as a file's whole name or a folder's, not as a word
/// among others. A trailing date is optional, as in `NEWS-2026.md`.
const WHOLE: [&str; 2] = ["news", "history"];

/// The lowercase words of a file or folder name. A name splits at separators, between letters
/// and digits, and where a lowercase letter meets an uppercase one. Changelog words also split
/// after acronyms of at least two capitals. A version mark before a digit is its own word, so
/// `CHANGELOGv2` gives `changelog`, `v`, and `2`.
fn words(name: &str, split_acronyms: bool) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for (index, &c) in chars.iter().enumerate() {
        if !c.is_ascii_alphanumeric() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            continue;
        }
        let split = index > 0 && !word.is_empty() && {
            let before = chars[index - 1];
            let next = chars.get(index + 1);
            (before.is_ascii_lowercase() && c.is_ascii_uppercase())
                || (split_acronyms
                    && index >= 2
                    && chars[index - 2].is_ascii_uppercase()
                    && before.is_ascii_uppercase()
                    && c.is_ascii_uppercase()
                    && next.is_some_and(char::is_ascii_lowercase)
                    && !(next == Some(&'v')
                        && chars.get(index + 2).is_some_and(char::is_ascii_digit)))
                || (before.is_ascii_alphabetic() && c.is_ascii_digit())
                || (before.is_ascii_digit() && c.is_ascii_alphabetic())
        };
        if split {
            // A version mark such as the `v` of `CHANGELOGv2` is its own word.
            let mark = c.is_ascii_digit() && word.len() > 1 && word.ends_with(['v', 'V']);
            let tail = if mark { word.pop() } else { None };
            words.push(std::mem::take(&mut word));
            if let Some(tail) = tail {
                words.push(tail.to_string());
            }
        }
        word.push(c);
    }
    if !word.is_empty() {
        words.push(word);
    }
    words.iter().map(|word| word.to_ascii_lowercase()).collect()
}

/// Whether a run of whole words in `words` spells one of the names, such as `release` and
/// `notes`. A name that only spans parts of words, as in `exchange-login`, doesn't count.
fn names_a_changelog(stem: &str) -> bool {
    let words = words(without_date(stem), true);
    (0..words.len()).any(|first| {
        (first + 1..=words.len()).any(|last| {
            let joined = words[first..last].concat();
            NAMES.contains(&joined.as_str())
                && (!WHOLE.contains(&joined.as_str()) || (first == 0 && last == words.len()))
        })
    })
}

/// The raw name without a trailing `-YYYY` or valid `-YYYY-MM-DD`.
fn without_date(name: &str) -> &str {
    let Some((prefix, last)) = name.rsplit_once('-') else {
        return name;
    };
    if last.len() == 4 && is_number(last) {
        return prefix;
    }
    if last.len() == 2
        && let Some((prefix, month)) = prefix.rsplit_once('-')
        && month.len() == 2
        && let Some((prefix, year)) = prefix.rsplit_once('-')
        && year.len() == 4
        && [year, month, last].into_iter().all(is_number)
        && is_calendar_date(year, month, last)
    {
        return prefix;
    }
    name
}

fn is_calendar_date(year: &str, month: &str, day: &str) -> bool {
    let (Ok(year), Ok(month), Ok(day)) =
        (year.parse::<u16>(), month.parse::<u8>(), day.parse::<u8>())
    else {
        return false;
    };
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 => 28 + u8::from(leap),
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return false,
    };
    (1..=days).contains(&day)
}

fn is_number(word: &str) -> bool {
    word.chars().all(|c| c.is_ascii_digit())
}

/// Whether the stem names a stable release, such as `release-1.2.0` or `release-v1.2.0`.
fn names_a_release(stem: &str) -> bool {
    let words = words(stem, false);
    let version = words.get(1..).unwrap_or_default();
    words.first().is_some_and(|word| word == "release")
        && version.iter().any(|word| is_number(word))
        && version
            .iter()
            .all(|word| is_number(word.trim_start_matches('v')))
}

/// Whether the original stem ends with a prerelease suffix, such as `-rc1` or `-beta.2`.
fn names_a_prerelease(stem: &str) -> bool {
    let Some((release, suffix)) = stem.rsplit_once('-') else {
        return false;
    };
    let suffix = suffix.to_ascii_lowercase();
    // The word split drops `+`, so the raw prefix must hold only version spelling characters.
    release
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && release.ends_with(|c: char| c.is_ascii_digit())
        && ["alpha", "beta", "rc"]
            .into_iter()
            .find_map(|mark| suffix.strip_prefix(mark))
            .is_some_and(|tail| {
                let number = tail.strip_prefix('.').unwrap_or(tail);
                tail.is_empty() || (!number.is_empty() && is_number(number))
            })
        && names_a_release(release)
}

/// Whether the file name or an enclosing folder marks `path` as a changelog or release notes.
fn is_changelog(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    names_a_changelog(stem)
        || names_a_release(stem)
        || names_a_prerelease(stem)
        || parts.iter().any(|folder| {
            let joined = words(without_date(folder), true).concat();
            // `release` and `releases` mark folders only.
            NAMES.contains(&joined.as_str()) || joined == "release" || joined == "releases"
        })
}

/// What the rule reads of a tracked path: every Markdown file outside a `fixtures` folder, except
/// a changelog or release notes.
pub(super) fn applies(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "md")
        && !path.split('/').any(|part| part == "fixtures")
        && !is_changelog(path)
}

/// The finding on a line that links to a pull request of this repository.
const MESSAGE: &str = "This line links to a pull request of this repository. State the fact the pull request stood for, such as what was run, when, and the result. A link to an issue, or to a pull request in another repository, can be cited as a source.";

/// A finding for each line of the Markdown file `text` that links to a pull request of this
/// repository, by an absolute or a relative link. The rule reads lines as the link rule
/// does, so code blocks, inline code, and HTML comments hold no link, and it skips each
/// generated block between `<!-- name:start -->` and `<!-- name:end -->`, such as a coverage
/// matrix. An opening marker without its end is a finding on its own line, and the lines after
/// it are still read, so a typo in an end marker can't hide a link.
pub(super) fn check(path: &str, text: &str) -> Vec<Finding> {
    let lines = markdown::outside_code(text);
    let mut findings = Vec::new();
    let mut comment = false;
    let mut index = 0;
    while index < lines.len() {
        let (number, line) = &lines[index];
        let marker = line.trim();
        if let Some(name) = marker
            .strip_prefix("<!-- ")
            .and_then(|rest| rest.strip_suffix(":start -->"))
        {
            let end = format!("<!-- {name}:end -->");
            // The block ends at its end marker, but only if no opener of the same name comes
            // first: that opener's end belongs to its own block.
            let next = lines[index + 1..]
                .iter()
                .position(|(_, line)| line.trim() == end || line.trim() == marker);
            if let Some(offset) = next.filter(|offset| lines[index + 1 + offset].1.trim() == end) {
                index += offset + 2;
                continue;
            }
            findings.push(Finding::error(
                path,
                *number,
                format!("This generated block has no `{end}` line, so the pull request link rule reads every line after it. Add the end marker after the block."),
            ));
            index += 1;
            continue;
        }
        let prose = links::without_comments(&markdown::without_code(line), &mut comment);
        if links_to_pull_request(&prose) {
            findings.push(Finding::error(path, *number, MESSAGE));
        }
        index += 1;
    }
    findings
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
        for path in ["README.md", "factory/prompts/notes.md", "docs/start.md"] {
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

    #[test]
    fn an_opening_marker_without_its_end_fails_and_later_links_still_fail() {
        let text = "<!-- coverage-matrix:start -->\n| Case |\n<!-- coverage-matrix:edn -->\n\nSee [it](https://github.com/Azure/double/pull/1002).\n";
        let found = messages("docs/services/service-bus/README.md", text);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("README.md:1:"), "{found:?}");
        assert!(
            found[0].contains("<!-- coverage-matrix:end -->"),
            "{found:?}"
        );
        assert!(found[1].contains("README.md:5:"), "{found:?}");
    }

    #[test]
    fn an_opening_marker_without_its_end_keeps_the_next_block_s_end_for_that_block() {
        let text = "<!-- coverage-matrix:start -->\n| Case |\n\nSee [it](https://github.com/Azure/double/pull/1002).\n\n<!-- coverage-matrix:start -->\n| [Run](https://github.com/Azure/double/pull/1003) |\n<!-- coverage-matrix:end -->\n";
        let found = messages("docs/services/service-bus/README.md", text);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("README.md:1:"), "{found:?}");
        assert!(
            found[0].contains("<!-- coverage-matrix:end -->"),
            "{found:?}"
        );
        assert!(found[1].contains("README.md:4:"), "{found:?}");
    }

    const LINKS: &str = "# Notes\n\nFixed in [#12](https://github.com/Azure/double/pull/12).\nThanks to @newcomer for their first pull request, see [#13](../../pull/13) too.\n";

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
            "docs/release_notes/1.md",
            "docs/releasenotes/1.md",
            "docs/whats-new/1.md",
            "docs/changelogs/1.md",
            "docs/change-log/1.md",
            "docs/release-note.md",
            "docs/release-1.2.0.md",
            "docs/release-v1.2.0.md",
            "docs/release/v2.md",
            "docs/ReleaseNotes2026.md",
            "docs/ReleaseNotesV2.md",
            "docs/EventHubsReleaseNotes.md",
            "docs/CHANGELOG2026.md",
            "docs/CHANGELOGv2.md",
            "docs/WhatsNew2026.md",
            "docs/HISTORY.md",
            "docs/release-1.2.0-rc1.md",
            "docs/release-1.2.0-beta.2.md",
            "docs/release-1.2.0-alpha.md",
            "docs/NEWS-2026.md",
            "docs/NEWS-2026-01-15.md",
            "docs/release-notes-2026/entry.md",
            "docs/changelog-2026/entry.md",
            "docs/SDKReleaseNotes.md",
            "docs/APIChangelog.md",
            "docs/release-notes-2026-01-15/entry.md",
        ] {
            assert_eq!(messages(path, LINKS), Vec::<String>::new(), "{path}");
        }
    }

    #[test]
    fn pages_that_only_resemble_a_changelog_name_still_fail() {
        for path in [
            "docs/exchanges.md",
            "docs/release-process.md",
            "docs/releases.md",
            "docs/releases-guide.md",
            "docs/README.md",
            "docs/factory-history.md",
            "docs/news-feed.md",
            "docs/exchange-login.md",
            "docs/exchange-logs.md",
            "docs/release-v.md",
            "docs/release-roadmap-2026.md",
            "docs/news-feed-2026.md",
            "docs/newsletter-2026.md",
            "docs/releases-guide-2026/entry.md",
            "docs/SDKReleases.md",
            "docs/XMLHistoryParser.md",
        ] {
            assert_eq!(messages(path, LINKS).len(), 2, "{path}");
        }
    }

    #[test]
    fn changelog_and_release_name_boundaries_preserve_base_outcomes() {
        for path in [
            "docs/RELEASEv2.md",
            "docs/release-1.v2.md",
            "docs/RELEASev2.md",
            "docs/release-1.vvv2.md",
        ] {
            assert_eq!(messages(path, LINKS), Vec::<String>::new(), "{path}");
        }
        for path in [
            "docs/release-1.2.0+rc1.md",
            "docs/release-1.2.0rc1.md",
            "docs/NEWS-2026-02-30.md",
            "docs/release-notes-2026-13-01/entry.md",
            "docs/eXChanges.md",
            "docs/release-1.2.0-v-rc1.md",
            "docs/release-1.2.0-rc_1.md",
            "docs/release-1.2.0+7-rc1.md",
            "docs/NEWS-2026+01+15.md",
            "docs/NEWS-2026-01-15+.md",
            "docs/NEWS_2026_01_15.md",
            "docs/NEWS 2026 01 15.md",
            "docs/NEWS+2026.md",
            "docs/NEWS2026.md",
            "docs/release-notes-2026_01_15/entry.md",
            "docs/changelog2026/entry.md",
        ] {
            assert_eq!(messages(path, LINKS).len(), 2, "{path}");
        }
    }
}
