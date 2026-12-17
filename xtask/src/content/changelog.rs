//! Rules for `CHANGELOG.md`: the form of each entry under `## [Unreleased]`
//! and the number in each pull request link.

use std::ops::RangeInclusive;

use super::{Finding, Scope};

pub(super) const PATH: &str = "CHANGELOG.md";

const UNRELEASED: &str = "## [Unreleased]";
const PULL: &str = "https://github.com/Azure/double/pull/";
const PROFILE: &str = "https://github.com/";

/// Numbers that stand in for a pull request number before the pull request
/// exists. The repository's pull requests are numbered far below them.
const PLACEHOLDERS: RangeInclusive<u32> = 9900..=9999;

const CREDIT: &str = "End it with `([#<number>](https://github.com/Azure/double/pull/<number>) by [@<handle>](https://github.com/<handle>))`.";

const MERGES: [&str; 5] = [
    "Merge pull request ",
    "Merge branch ",
    "Merge remote-tracking branch ",
    "Merge tag ",
    "Merge commit ",
];

/// A Markdown link whose text starts with `#` and whose URL is an Azure Double
/// pull request.
#[derive(Debug, PartialEq, Eq)]
struct PullLink<'a> {
    label: &'a str,
    number: &'a str,
}

/// Checks every pull request link in the file and every entry under
/// `## [Unreleased]`. A placeholder number is a warning in staged files, where
/// a contributor writes one before the pull request has a number, and an
/// error otherwise. A file without that section passes, because the release
/// workflow checks its release commit after it renames the section to the
/// release's version.
pub(super) fn check(path: &str, text: &str, scope: Scope) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut unreleased = false;
    for (index, line) in text.lines().enumerate() {
        let error = |message: String| Finding::error(path, index + 1, message);
        let links = pull_links(line);
        for link in &links {
            if placeholder(link.label) || placeholder(link.number) {
                findings.push(Finding {
                    warning: scope == Scope::Staged,
                    ..error(format!(
                        "The pull request link [#{}]({PULL}{}) uses a placeholder number. Replace it with the pull request's number in the text and the URL.",
                        link.label, link.number
                    ))
                });
            }
            if link.label != link.number {
                findings.push(error(format!(
                    "The pull request link's text #{} differs from its URL's number {}. Use the pull request's number in both.",
                    link.label, link.number
                )));
            }
        }
        if line == UNRELEASED {
            unreleased = true;
            continue;
        }
        if line.starts_with("## ") {
            unreleased = false;
        }
        if let Some(entry) = list_item(line).filter(|_| unreleased) {
            findings.extend(check_entry(entry, !links.is_empty()).map(error));
        }
    }
    findings
}

/// Returns the problems with one entry under `## [Unreleased]`, given whether
/// its line has a pull request link.
fn check_entry(entry: &str, has_pull: bool) -> impl Iterator<Item = String> {
    if MERGES.iter().any(|merge| entry.starts_with(merge)) {
        return vec![
            "The entry records a merge commit. Describe the change it made instead.".to_owned(),
        ]
        .into_iter();
    }
    let contributor = contributor_link(entry);
    let mut problems = Vec::new();
    if !has_pull {
        problems.push(format!(
            "The entry has no link to its Azure/double pull request. {CREDIT}"
        ));
    }
    if !contributor {
        problems.push(format!(
            "The entry has no link to its contributor's GitHub profile. {CREDIT}"
        ));
    }
    if has_pull && contributor && !ends_with_credit(entry) {
        problems.push(format!(
            "The entry doesn't end with its pull request and contributor links. {CREDIT}"
        ));
    }
    problems.into_iter()
}

/// Returns the text of a Markdown list item, or `None` for another line.
fn list_item(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let rest = line.strip_prefix(['-', '*', '+']).or_else(|| {
        let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        (digits > 0)
            .then(|| line[digits..].strip_prefix(['.', ')']))
            .flatten()
    })?;
    rest.starts_with([' ', '\t']).then(|| rest.trim_start())
}

fn pull_links(line: &str) -> Vec<PullLink<'_>> {
    let mut links = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find("[#") {
        rest = &rest[start + 2..];
        let Some((label, after)) = rest.split_once("](") else {
            break;
        };
        if label.contains(['[', ']']) {
            continue;
        }
        let Some((url, _)) = after.split_once(')') else {
            break;
        };
        if let Some(number) = url.strip_prefix(PULL) {
            links.push(PullLink { label, number });
        }
    }
    links
}

/// Whether a pull request number is missing or stands in for one: it isn't a
/// whole number written with digits only and no leading zero, or it is in
/// [`PLACEHOLDERS`].
fn placeholder(number: &str) -> bool {
    number.is_empty()
        || !number.bytes().all(|byte| byte.is_ascii_digit())
        || number.starts_with('0')
        || number
            .parse::<u32>()
            .is_ok_and(|value| PLACEHOLDERS.contains(&value))
}

fn is_handle(handle: &str) -> bool {
    handle.starts_with(|c: char| c.is_ascii_alphanumeric())
        && handle
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Whether the text holds `[@<handle>](https://github.com/<handle>)`.
fn contributor_link(text: &str) -> bool {
    text.match_indices("[@").any(|(start, _)| {
        let rest = &text[start + 2..];
        rest.split_once("](").is_some_and(|(handle, after)| {
            is_handle(handle)
                && after
                    .strip_prefix(PROFILE)
                    .and_then(|url| url.strip_prefix(handle))
                    .is_some_and(|url| url.starts_with(')'))
        })
    })
}

/// Whether the entry ends with `([#N](<pull N>) by [@h](<profile h>))`.
fn ends_with_credit(entry: &str) -> bool {
    let Some(inner) = entry
        .trim_end()
        .strip_suffix(')')
        .and_then(|entry| entry.rsplit_once(" ([#"))
        .map(|(_, credit)| credit)
    else {
        return false;
    };
    let Some((pull, contributor)) = inner.split_once(") by [@") else {
        return false;
    };
    pull.split_once("](").is_some_and(|(label, url)| {
        url.strip_prefix(PULL)
            .is_some_and(|number| plain(label) && plain(number))
    }) && contributor
        .split_once("](")
        .is_some_and(|(handle, url)| is_handle(handle) && url == format!("{PROFILE}{handle})"))
}

/// Whether a link's text or URL part is one word with no Markdown link
/// punctuation, so the credit holds nothing between its two links.
fn plain(part: &str) -> bool {
    !part.is_empty()
        && !part.contains(|c: char| c.is_whitespace() || matches!(c, '[' | ']' | '(' | ')'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "- Add help. ([#41](https://github.com/Azure/double/pull/41) by [@sample-user](https://github.com/sample-user))";

    fn changelog(entries: &str) -> String {
        format!(
            "# Changelog\n\n{UNRELEASED}\n\n### Added\n\n{entries}\n\n## [0.1.0]\n\n- Merge branch x\n"
        )
    }

    fn messages(entries: &str, scope: Scope) -> Vec<String> {
        check(PATH, &changelog(entries), scope)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn a_well_formed_entry_passes() {
        assert_eq!(messages(GOOD, Scope::Tree), Vec::<String>::new());
        let numbered = GOOD.replacen("- ", "1. ", 1);
        assert_eq!(messages(&numbered, Scope::Tree), Vec::<String>::new());
    }

    #[test]
    fn a_released_changelog_without_unreleased_passes() {
        let released = changelog(GOOD).replace(UNRELEASED, "## [0.2.0] - 2026-12-17");

        assert_eq!(check(PATH, &released, Scope::Tree), Vec::new());
    }

    #[test]
    fn link_text_and_url_must_carry_the_same_number() {
        let entry = GOOD.replace("[#41]", "[#42]");

        assert_eq!(
            messages(&entry, Scope::Tree),
            [
                "error: CHANGELOG.md:7: The pull request link's text #42 differs from its URL's number 41. Use the pull request's number in both."
            ]
        );
    }

    #[test]
    fn links_outside_unreleased_are_checked_too() {
        let text = format!(
            "{}- Old. ([#7](https://github.com/Azure/double/pull/8) by [@a](https://github.com/a))\n",
            changelog(GOOD)
        );

        let findings = check(PATH, &text, Scope::Tree);

        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].line, 12);
    }

    #[test]
    fn a_placeholder_warns_when_staged_and_fails_otherwise() {
        for placeholder in ["9907", "99xx"] {
            let entry = GOOD.replace("41", placeholder);
            let message = format!(
                "CHANGELOG.md:7: The pull request link [#{placeholder}](https://github.com/Azure/double/pull/{placeholder}) uses a placeholder number. Replace it with the pull request's number in the text and the URL."
            );

            assert_eq!(
                messages(&entry, Scope::Staged),
                [format!("warning: {message}")]
            );
            assert_eq!(messages(&entry, Scope::Tree), [format!("error: {message}")]);
        }
    }

    #[test]
    fn a_placeholder_does_not_hide_a_different_number() {
        let entry = GOOD.replace("[#41]", "[#9907]");

        assert_eq!(
            messages(&entry, Scope::Staged),
            [
                "warning: CHANGELOG.md:7: The pull request link [#9907](https://github.com/Azure/double/pull/41) uses a placeholder number. Replace it with the pull request's number in the text and the URL.",
                "error: CHANGELOG.md:7: The pull request link's text #9907 differs from its URL's number 41. Use the pull request's number in both."
            ]
        );
    }

    #[test]
    fn a_number_with_a_sign_or_a_leading_zero_is_a_placeholder() {
        for number in ["+41", "041"] {
            let entry = GOOD.replace("41", number);

            for scope in [Scope::Staged, Scope::Tree] {
                let found = messages(&entry, scope);
                assert_eq!(found.len(), 1, "{number}: {found:?}");
                assert!(
                    found[0].contains("uses a placeholder number"),
                    "{number}: {found:?}"
                );
            }
        }
    }

    #[test]
    fn bracketed_text_before_the_credit_is_not_a_link() {
        let entry = GOOD.replace("Add help.", "Handle [#42] in help.");

        assert_eq!(messages(&entry, Scope::Tree), Vec::<String>::new());
    }

    #[test]
    fn real_numbers_near_the_placeholders_are_not_placeholders() {
        for number in ["9899", "10000", "235", "4294967296"] {
            let entry = GOOD.replace("41", number);
            assert_eq!(
                messages(&entry, Scope::Tree),
                Vec::<String>::new(),
                "{number}"
            );
        }
    }

    #[test]
    fn an_entry_needs_its_pull_request_and_contributor_links() {
        let no_pull = "- Add help. (by [@sample-user](https://github.com/sample-user))";
        let other_repository = GOOD.replace("Azure/double/pull", "Azure/other/pull");
        let wrong_profile = GOOD.replace("github.com/sample-user", "github.com/other-user");

        for entry in [no_pull, &other_repository] {
            let found = messages(entry, Scope::Tree);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(
                found[0].contains("no link to its Azure/double pull request"),
                "{found:?}"
            );
        }
        let found = messages(&wrong_profile, Scope::Tree);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("no link to its contributor's GitHub profile"),
            "{found:?}"
        );
    }

    #[test]
    fn the_links_must_end_the_entry() {
        let trailing = format!("{GOOD} More text.");
        let leading = "- ([#41](https://github.com/Azure/double/pull/41) by [@sample-user](https://github.com/sample-user)) Add help.";
        let between = GOOD.replace("/41) by", "/41) extra) by");

        for entry in [trailing.as_str(), leading, between.as_str()] {
            assert_eq!(
                messages(entry, Scope::Tree),
                [format!(
                    "error: CHANGELOG.md:7: The entry doesn't end with its pull request and contributor links. {CREDIT}"
                )]
            );
        }
    }

    #[test]
    fn a_merge_commit_entry_is_an_error_only_under_unreleased() {
        let found = messages("- Merge pull request #5 from fork/branch", Scope::Tree);

        assert_eq!(
            found,
            [
                "error: CHANGELOG.md:7: The entry records a merge commit. Describe the change it made instead."
            ]
        );
    }
}
