//! The link rule: each relative link in a tracked Markdown file names a file or
//! a folder that Git tracks, and a `#fragment` into a Markdown file names a
//! heading there.
//!
//! The rule reads inline links, images, and link reference definitions outside
//! code blocks, inline code, and HTML comments. It skips a target with a
//! scheme, such as `https:` or `mailto:`, so it needs no network. Where it
//! can't tell whether text is a link or a heading, it reports nothing.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use azure_double_markdown::{self as markdown, decoded, definition};

use super::Finding;
use crate::operations;

/// Whether the rule reads the file: Markdown, except fixtures, which hold test
/// data.
pub(super) fn applies(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        && !path.split('/').any(|part| part == "fixtures")
}

/// Checks the links of each page in `pages`, which maps a tracked Markdown
/// file's path to its text, against `paths`, every path that Git tracks.
pub(super) fn check(paths: &[String], pages: &BTreeMap<String, String>) -> Vec<Finding> {
    let files: HashSet<&str> = paths.iter().map(String::as_str).collect();
    let folders: HashSet<&str> = paths
        .iter()
        .flat_map(|path| path.match_indices('/').map(|(end, _)| &path[..end]))
        .collect();
    let mut anchors: HashMap<&str, HashSet<String>> = HashMap::new();
    let mut findings = Vec::new();
    for (path, text) in pages {
        // A YAML file's links are in its values, which hold Markdown once decoded.
        let parts = if operations::applies(path) {
            operations::texts(text)
        } else {
            vec![operations::Text {
                line: 1,
                literal: true,
                markdown: text.clone(),
            }]
        };
        for part in &parts {
            let mut comment = false;
            for (number, line) in markdown::outside_code(&part.markdown) {
                let prose = without_comments(&markdown::without_code(line), &mut comment);
                for target in targets(&prose) {
                    let problem = problem(path, &target, &files, &folders, pages, &mut anchors);
                    findings.extend(problem.map(|message| {
                        let after = if part.literal { number - 1 } else { 0 };
                        Finding::error(path, part.line + after, message)
                    }));
                }
            }
        }
    }
    findings
}

/// Each file that the Markdown `text` of the page at `path` links or shows, from the
/// repository's root, with the number of the line that names it. Beyond what the link rule
/// checks, it reads the parsed page's destinations, which may be on a later line than their
/// label, HTML sources, and a link whose text wraps, so that a caller that deletes unlinked
/// files errs toward keeping one.
pub(crate) fn linked(path: &str, text: &str) -> Vec<(usize, String)> {
    let mut comment = false;
    let mut names = markdown::destinations(text);
    for (number, line) in markdown::outside_code(text) {
        let prose = without_comments(&markdown::without_code(line), &mut comment);
        names.extend(targets(&prose).into_iter().map(|name| (number, name)));
        for opening in ["src=\"", "src='", "srcset=\"", "srcset='"] {
            names.extend(prose.split(opening).skip(1).filter_map(|rest| {
                let end = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',');
                rest.split(end).next().map(|name| (number, name.to_owned()))
            }));
        }
        if let Some((before, after)) = prose.split_once("](")
            && !before.contains('[')
        {
            names.extend(destination(after).map(|name| (number, name)));
        }
    }
    let mut found = Vec::new();
    for (number, name) in names {
        let file = name.split(['#', '?']).next().unwrap_or_default();
        if !file.is_empty()
            && !external(file)
            && let Some(resolved) = resolve(path, &decoded(file))
        {
            found.push((number, resolved));
        }
    }
    found
}

/// Returns the line without the text of each HTML comment. `open` says
/// whether a comment that an earlier line opened still runs, and the function
/// updates it.
pub(super) fn without_comments(line: &str, open: &mut bool) -> String {
    let mut kept = String::new();
    let mut rest = line;
    loop {
        let (mark, length) = if *open { ("-->", 3) } else { ("<!--", 4) };
        let Some(at) = rest.find(mark) else {
            if !*open {
                kept.push_str(rest);
            }
            return kept;
        };
        if !*open {
            kept.push_str(&rest[..at]);
        }
        rest = &rest[at + length..];
        *open = !*open;
    }
}

/// Returns what is wrong with one link target in the page at `path`, or `None`
/// for a target that resolves or that the rule skips.
fn problem<'p>(
    path: &str,
    target: &str,
    files: &HashSet<&str>,
    folders: &HashSet<&str>,
    pages: &'p BTreeMap<String, String>,
    anchors: &mut HashMap<&'p str, HashSet<String>>,
) -> Option<String> {
    if external(target) {
        return None;
    }
    let (file, fragment) = target.split_once('#').unwrap_or((target, ""));
    let (file, query) = file
        .split_once('?')
        .map_or((file, None), |(file, query)| (file, Some(query)));
    let Some(resolved) = resolve(path, &decoded(file)) else {
        return Some(format!(
            "The link target {target} leaves the repository. Link to a file that Git tracks."
        ));
    };
    if !resolved.is_empty()
        && !files.contains(resolved.as_str())
        && !folders.contains(resolved.as_str())
    {
        return Some(format!(
            "The link target {target} names {resolved}, which Git doesn't track. Link to a tracked file or folder."
        ));
    }
    let (page, text) = pages.get_key_value(&resolved)?;
    let written = fragment;
    let fragment = decoded(fragment);
    // A query, as in `?plain=1`, shows the file's source, where a fragment
    // names lines. A browser reads `#top` as the top of any page.
    if fragment.is_empty()
        || fragment == "top"
        || query.is_some()
        || line_reference(&fragment)
        || markdown::names(
            anchors
                .entry(page)
                .or_insert_with(|| markdown::anchors(text)),
            written,
        )
    {
        return None;
    }
    Some(format!(
        "The link target {target} names the heading #{fragment}, which {resolved} doesn't have. Use the fragment of a heading in that file."
    ))
}

/// Whether the fragment names a line or a range of lines, as in `L3` or
/// `L3-L9`.
fn line_reference(fragment: &str) -> bool {
    let mut parts = fragment.split('-');
    let line = |part: &str| {
        part.strip_prefix('L')
            .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
    };
    parts.next().is_some_and(line) && parts.next().is_none_or(line) && parts.next().is_none()
}

/// Returns each link target on a line whose inline code and comments are
/// already gone: the target of a link reference definition, `[label]: target`,
/// or of each inline link or image, `[text](target)`. A target in `<` and `>`
/// comes without them, and a title after the target is left out. A bracket
/// after a backslash is text, so it starts and ends no link.
pub(super) fn targets(line: &str) -> Vec<String> {
    let line = line.replace("\\[", "  ").replace("\\]", "  ");
    if let Some(target) = definition(&line) {
        return vec![target];
    }
    let mut targets = Vec::new();
    let mut from = 0;
    while let Some(found) = line[from..].find("](") {
        let at = from + found;
        // The text of a link can hold an image, so any `[` before counts.
        if line[..at].contains('[') {
            targets.extend(destination(&line[at + 2..]));
        }
        from = at + 2;
    }
    targets
}

/// Returns the destination that starts `text`, which follows the `](` of an
/// inline link. The destination ends at the `)` that closes the link, so
/// parentheses inside it come in pairs.
fn destination(text: &str) -> Option<String> {
    let text = text.trim_start();
    if let Some(rest) = text.strip_prefix('<') {
        return rest.split_once('>').map(|(target, _)| target.to_owned());
    }
    let mut depth = 0_usize;
    for (at, character) in text.char_indices() {
        let end = match character {
            '(' => {
                depth += 1;
                false
            }
            ')' if depth > 0 => {
                depth -= 1;
                false
            }
            ')' => true,
            // A title can follow the destination, before the `)`.
            _ => character.is_whitespace() && text[at..].contains(')'),
        };
        if end {
            return (at > 0).then(|| text[..at].to_owned());
        }
        if character.is_whitespace() {
            break;
        }
    }
    // Nothing closes the link, so the line has no link here.
    None
}

/// Whether the target names something outside the repository: it starts with
/// a scheme, such as `https:` or `mailto:`, or with `//` and a host.
pub(super) fn external(target: &str) -> bool {
    let scheme = target.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    });
    scheme || target.starts_with("//")
}

/// Returns the path that `target` names from the file at `path`, from the
/// repository's root, or `None` when it climbs out of the repository. A target
/// that starts with `/` counts from the root, as GitHub reads it. An empty
/// target names the file itself.
fn resolve(path: &str, target: &str) -> Option<String> {
    if target.is_empty() {
        return Some(path.to_owned());
    }
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut parts: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        folder.split('/').filter(|part| !part.is_empty()).collect()
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn findings(files: &[(&str, &str)]) -> Vec<String> {
        let paths: Vec<String> = files.iter().map(|(path, _)| (*path).to_owned()).collect();
        let pages = files
            .iter()
            .filter(|(path, _)| applies(path))
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect();
        check(&paths, &pages)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn a_relative_link_names_a_tracked_file_or_folder() {
        let page = "[a](guide.md) [b](../src/lib.rs#L3) [c](../src) [d](/README.md) [e](.)\n\n![f](images/a.png) [g](<my page.md>) [h](my%20page.md \"Title\")\n[i](gone.md) and [j](../SRC/lib.rs)\n";
        let files = [
            ("docs/page.md", page),
            ("docs/guide.md", ""),
            ("docs/my page.md", ""),
            ("docs/images/a.png", ""),
            ("src/lib.rs", ""),
            ("README.md", ""),
        ];

        assert_eq!(
            findings(&files),
            [
                "error: docs/page.md:4: The link target gone.md names docs/gone.md, which Git doesn't track. Link to a tracked file or folder.",
                "error: docs/page.md:4: The link target ../SRC/lib.rs names SRC/lib.rs, which Git doesn't track. Link to a tracked file or folder.",
            ]
        );
    }

    #[test]
    fn a_link_that_leaves_the_repository_fails() {
        assert_eq!(
            findings(&[("docs/page.md", "[up](../../other/file.md)\n")]),
            [
                "error: docs/page.md:1: The link target ../../other/file.md leaves the repository. Link to a file that Git tracks."
            ]
        );
    }

    #[test]
    fn a_target_with_a_scheme_is_skipped() {
        let page = "[a](https://example.com/gone.md) [b](mailto:dev@example.com) [c](//example.com/x) [d](vscode://file/x)\n[e]: http://example.com/gone\n";

        assert_eq!(findings(&[("page.md", page)]), Vec::<String>::new());
    }

    #[test]
    fn a_fragment_names_a_heading_of_a_markdown_file() {
        let guide = "# The Guide\n\n## Run `cargo xtask ci`, twice!\n\n## [Don't repeat](x.md) yourself (DRY)\n\n### snake_case and kebab-case ##\n\n## Again\n\n## Again\n\n<a id=\"pinned\"></a> <a name='named'>\n\n```markdown\n## In a fence\n```\n";
        let page = "# Page\n\n[a](guide.md#the-guide) [b](guide.md#run-cargo-xtask-ci-twice) [c](guide.md#dont-repeat-yourself-dry)\n[d](guide.md#snake_case-and-kebab-case) [e](guide.md#again) [f](guide.md#again-1) [g](guide.md#pinned) [h](guide.md#named)\n[i](#page) [j](code.rs#L10) [k](folder#anything)\n[l](guide.md#in-a-fence) [m](#gone) [n](guide.md#again-2) [o](guide.md#The-Guide)\n";
        let files = [
            ("page.md", page),
            ("guide.md", guide),
            ("x.md", ""),
            ("code.rs", ""),
            ("folder/README.md", "# Folder\n"),
        ];

        assert_eq!(
            findings(&files),
            [
                "error: page.md:6: The link target guide.md#in-a-fence names the heading #in-a-fence, which guide.md doesn't have. Use the fragment of a heading in that file.",
                "error: page.md:6: The link target #gone names the heading #gone, which page.md doesn't have. Use the fragment of a heading in that file.",
                "error: page.md:6: The link target guide.md#again-2 names the heading #again-2, which guide.md doesn't have. Use the fragment of a heading in that file.",
                "error: page.md:6: The link target guide.md#The-Guide names the heading #The-Guide, which guide.md doesn't have. Use the fragment of a heading in that file.",
            ]
        );
    }

    #[test]
    fn a_link_reference_definition_is_checked() {
        let page = "See [the guide][guide] and a note[^1].\n\n[guide]: gone.md \"The guide\"\n[other]: <page.md>\n[^1]: A footnote, not a link.\n";

        assert_eq!(
            findings(&[("page.md", page)]),
            [
                "error: page.md:3: The link target gone.md names gone.md, which Git doesn't track. Link to a tracked file or folder."
            ]
        );
    }

    #[test]
    fn code_is_skipped() {
        let page = "Write `[text](gone.md)` for a link.\n\n```markdown\n[text](gone.md)\n```\n\n- ~~~\n  [text](gone.md)\n  ~~~\n\nA lone ](gone.md) has no text before it, and [text](gone.md is never closed.\n";

        assert_eq!(findings(&[("page.md", page)]), Vec::<String>::new());
    }

    #[test]
    fn a_target_can_hold_parentheses_in_pairs() {
        let files = [
            ("page.md", "[a](notes_(old).md) [b](gone_(old).md)\n"),
            ("notes_(old).md", ""),
        ];

        assert_eq!(
            findings(&files),
            [
                "error: page.md:1: The link target gone_(old).md names gone_(old).md, which Git doesn't track. Link to a tracked file or folder."
            ]
        );
    }

    #[test]
    fn the_rule_reads_markdown_outside_fixtures() {
        for path in ["README.md", "docs/page.md", ".github/skills/a/SKILL.MD"] {
            assert!(applies(path), "{path}");
        }
        for path in ["src/lib.rs", "factory/fixtures/docs/README.md", "notes.mdx"] {
            assert!(!applies(path), "{path}");
        }
    }

    #[test]
    fn a_setext_heading_is_a_fragment() {
        let guide =
            "The Title\n=========\n\nText.\n\nA Section\n---\n\nText.\n\n---\n\nAfter a rule.\n";
        let page = "[a](guide.md#the-title) [b](guide.md#a-section)\n[c](guide.md#text)\n";

        assert_eq!(
            findings(&[("page.md", page), ("guide.md", guide)]),
            [
                "error: page.md:2: The link target guide.md#text names the heading #text, which guide.md doesn't have. Use the fragment of a heading in that file."
            ]
        );
    }

    #[test]
    fn a_line_reference_or_a_query_is_no_heading() {
        let page = "# Page\n\n[a](guide.md?plain=1#L3) [b](guide.md#L3) [c](guide.md#L3-L9) [d](guide.md?plain=1#anything) [e](#top)\n[f](guide.md#L3-gone) [g](gone.md?plain=1#L3)\n";

        assert_eq!(
            findings(&[("page.md", page), ("guide.md", "# Guide\n")]),
            [
                "error: page.md:4: The link target guide.md#L3-gone names the heading #L3-gone, which guide.md doesn't have. Use the fragment of a heading in that file.",
                "error: page.md:4: The link target gone.md?plain=1#L3 names gone.md, which Git doesn't track. Link to a tracked file or folder.",
            ]
        );
    }

    #[test]
    fn a_reference_link_in_a_heading_leaves_out_its_label() {
        let guide =
            "## A [ref link][r] heading\n\n## An [undefined link][u] heading\n\n[r]: page.md\n";
        let page = "[a](guide.md#a-ref-link-heading) [b](guide.md#an-undefined-linku-heading)\n[c](guide.md#a-ref-linkr-heading)\n";

        assert_eq!(
            findings(&[("page.md", page), ("guide.md", guide)]),
            [
                "error: page.md:2: The link target guide.md#a-ref-linkr-heading names the heading #a-ref-linkr-heading, which guide.md doesn't have. Use the fragment of a heading in that file."
            ]
        );
    }

    #[test]
    fn a_line_with_text_after_its_label_is_prose() {
        let page = "[Note]: see [the guide](gone.md) for more.\n[TODO]: write this section\n- [x]: done\n- [ ]: open\n[a]: page.md \"Title\"\n[b]: page.md 'Title'\n[c]: <page.md> (Title)\n[d]: other.md (Title)\n[e]: other.md and more\n";

        assert_eq!(
            findings(&[("page.md", page)]),
            [
                "error: page.md:1: The link target gone.md names gone.md, which Git doesn't track. Link to a tracked file or folder.",
                "error: page.md:8: The link target other.md names other.md, which Git doesn't track. Link to a tracked file or folder.",
            ]
        );
    }

    #[test]
    fn escaped_brackets_comments_and_indented_code_are_skipped() {
        let page = "Write \\[text\\](gone.md) for a link.\n\n<!-- [a](gone.md) --> [b](missing.md) <!-- [c](gone.md)\n[d](gone.md)\n--> [e](absent.md)\n\n    [f](gone.md)\n    # In code\n\n- item\n\n    [g](lost.md)\n\n[h](#in-code)\n";

        assert_eq!(
            findings(&[("page.md", page)]),
            [
                "error: page.md:3: The link target missing.md names missing.md, which Git doesn't track. Link to a tracked file or folder.",
                "error: page.md:5: The link target absent.md names absent.md, which Git doesn't track. Link to a tracked file or folder.",
                "error: page.md:12: The link target lost.md names lost.md, which Git doesn't track. Link to a tracked file or folder.",
                "error: page.md:14: The link target #in-code names the heading #in-code, which page.md doesn't have. Use the fragment of a heading in that file.",
            ]
        );
    }

    #[test]
    fn a_fragment_is_decoded_before_it_is_compared() {
        let page = "# Caf\u{e9}\n\n[a](#caf%C3%A9) [b](#caf\u{e9}) [c](#caf%C3%A8)\n";

        assert_eq!(
            findings(&[("page.md", page)]),
            [
                "error: page.md:3: The link target #caf%C3%A8 names the heading #caf\u{e8}, which page.md doesn't have. Use the fragment of a heading in that file."
            ]
        );
    }

    #[test]
    fn an_element_id_and_a_quoted_heading_are_fragments() {
        let guide = "<h2 id=\"one\">One</h2>\n<div id='two'>\n<a id=three></a>\n<input name=\"four\">\n\n> ## Quoted Heading\n\n> Quoted Title\n> ============\n";
        let page = "[a](guide.md#one) [b](guide.md#two) [c](guide.md#three) [d](guide.md#quoted-heading) [e](guide.md#quoted-title)\n[f](guide.md#four)\n";

        assert_eq!(
            findings(&[("page.md", page), ("guide.md", guide)]),
            [
                "error: page.md:2: The link target guide.md#four names the heading #four, which guide.md doesn't have. Use the fragment of a heading in that file."
            ]
        );
    }

    #[test]
    fn the_target_around_an_image_is_checked() {
        let files = [
            (
                "page.md",
                "[![alt](image.png)](gone.md) [![alt](lost.png)](page.md)\n",
            ),
            ("image.png", ""),
        ];

        assert_eq!(
            findings(&files),
            [
                "error: page.md:1: The link target gone.md names gone.md, which Git doesn't track. Link to a tracked file or folder.",
                "error: page.md:1: The link target lost.png names lost.png, which Git doesn't track. Link to a tracked file or folder.",
            ]
        );
    }
}
