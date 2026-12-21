//! The fragment that a link can name in a Markdown file.

use std::collections::{HashMap, HashSet};

use pulldown_cmark::{Event, Tag, TagEnd};

use crate::parser;

/// Returns each fragment that a link can name in a Markdown file.
///
/// A fragment is the slug of a heading, or an `id` of an HTML element or a
/// `name` of an `<a>` element. The page is read as `CommonMark`, so a heading
/// is an ATX heading (`#` to `######`) or a setext heading (text above `=` or
/// `-`) wherever `CommonMark` finds one, including in a list item or a block
/// quote, and a line in a code block or an HTML block is no heading.
#[must_use]
pub fn anchors(text: &str) -> HashSet<String> {
    let mut found = HashSet::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut heading: Option<String> = None;
    let mut images = 0_usize;
    let mut comment = false;
    for event in parser(text) {
        match event {
            Event::Start(Tag::Heading { .. }) => heading = Some(String::new()),
            Event::End(TagEnd::Heading(_)) => {
                comment = false;
                let Some(title) = heading.take() else {
                    continue;
                };
                let slug = slug(&title);
                let count = seen.entry(slug.clone()).or_default();
                found.insert(if *count == 0 {
                    slug
                } else {
                    format!("{slug}-{count}")
                });
                *count += 1;
            }
            // An image shows no text, so its description is no part of a slug.
            Event::Start(Tag::Image { .. }) => images += 1,
            Event::End(TagEnd::Image) => images -= 1,
            Event::Text(text) | Event::Code(text) if images == 0 => {
                if let Some(title) = heading.as_mut() {
                    title.push_str(&text);
                }
            }
            // An HTML comment shows nothing, so an `id` in it names nothing. A comment runs
            // from `<!--` to `-->`, across the lines of an HTML block if it must.
            Event::Html(html) | Event::InlineHtml(html) => {
                found.extend(explicit(&uncommented(&html, &mut comment)));
            }
            Event::End(TagEnd::HtmlBlock | TagEnd::Paragraph) => {
                comment = false;
            }
            _ => {}
        }
    }
    found
}

/// Returns the target of the link reference definition that the line is, or
/// `None` for another line.
///
/// After the label and `:`, a definition has one
/// target, then at most a title in quotes or parentheses. A line with other
/// text there is prose, and so is a task list's `[x]:` and a footnote's
/// `[^1]:`. A target in `<` and `>` comes without them.
#[must_use]
pub fn definition(line: &str) -> Option<String> {
    let (label, rest) = line.strip_prefix('[')?.split_once("]:")?;
    if label.starts_with('^')
        || label.contains(['[', ']'])
        || matches!(label.trim(), "" | "x" | "X")
    {
        return None;
    }
    let rest = rest.trim();
    let (target, title) = match rest.strip_prefix('<') {
        Some(rest) => rest.split_once('>')?,
        None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
    };
    let title = title.trim();
    let titled = title.is_empty()
        || (title.len() >= 2
            && [('"', '"'), ('\'', '\''), ('(', ')')]
                .iter()
                .any(|(open, close)| title.starts_with(*open) && title.ends_with(*close)));
    (titled && !target.is_empty()).then(|| target.to_owned())
}

/// Returns the slug of a heading whose text a reader sees as `title`: in
/// lowercase, with each space as `-`, and without any character other than a
/// letter, a digit, `-`, or `_`.
///
/// `title` holds the text of the heading's text and code spans, so markup
/// that a reader doesn't see is already gone: emphasis marks, a link's target,
/// the label of a reference link, HTML tags, and backslash escapes, while a
/// character reference is the character it names. A heading that repeats an
/// earlier slug gets `-1`, `-2`, and so on, which `anchors` adds.
fn slug(title: &str) -> String {
    let mut slug = String::new();
    for character in title.chars() {
        if character.is_alphanumeric() || matches!(character, '-' | '_') {
            slug.extend(character.to_lowercase());
        } else if character == ' ' {
            slug.push('-');
        }
    }
    slug
}
/// Returns `html` without its HTML comments. `comment` says whether a comment
/// is open where `html` starts, and is left saying whether one is open where
/// it ends.
fn uncommented(html: &str, comment: &mut bool) -> String {
    let mut shown = String::new();
    let mut rest = html;
    loop {
        if *comment {
            let Some(end) = rest.find("-->") else {
                return shown;
            };
            rest = &rest[end + 3..];
            *comment = false;
        } else if let Some(start) = rest.find("<!--") {
            shown.push_str(&rest[..start]);
            rest = &rest[start + 4..];
            // `<!-->` and `<!--->` are whole comments.
            if let Some(after) = rest.strip_prefix('>').or_else(|| rest.strip_prefix("->")) {
                rest = after;
            } else {
                *comment = true;
            }
        } else {
            shown.push_str(rest);
            return shown;
        }
    }
}

/// Returns the `id` of each HTML element on the line, and the `name` of each
/// `<a>` element.
///
/// Each tag is read the way HTML reads it: its name, then its attributes, each
/// a name, optional whitespace around `=`, and a value in double quotes, in
/// single quotes, or unquoted up to whitespace or `>`. Names compare without
/// case, and when an element repeats an attribute, the first one counts. Text
/// inside an attribute's value is never a tag or an attribute of its own.
fn explicit(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        let name_end = rest
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>'))
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let anchor = name.eq_ignore_ascii_case("a");
        let (attributes, after) = attributes(&rest[name_end..]);
        let wanted = |key: &str| {
            attributes
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(key))
                .map(|(_, value)| (*value).to_owned())
        };
        found.extend(wanted("id"));
        if anchor {
            found.extend(wanted("name"));
        }
        rest = after;
    }
    found.retain(|value| !value.is_empty());
    found
}

/// Returns the attributes of a tag whose name `tag` follows, as name and value
/// pairs, and the text after the tag's `>`. A value whose quote doesn't close
/// on the line is left out.
fn attributes(tag: &str) -> (Vec<(&str, &str)>, &str) {
    let mut found = Vec::new();
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if let Some(after) = rest.strip_prefix('>') {
            return (found, after);
        }
        if rest.is_empty() {
            return (found, rest);
        }
        let first = rest.chars().next().map_or(0, char::len_utf8);
        let end = rest[first..]
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>' | '='))
            .map_or(rest.len(), |end| end + first);
        let name = &rest[..end];
        rest = rest[end..].trim_start_matches(|c: char| c.is_ascii_whitespace());
        let Some(value) = rest.strip_prefix('=') else {
            found.push((name, ""));
            continue;
        };
        rest = value.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let value = if let Some(quote @ ('"' | '\'')) = rest.chars().next() {
            let Some(close) = rest[1..].find(quote) else {
                return (found, "");
            };
            let value = &rest[1..=close];
            rest = &rest[close + 2..];
            value
        } else {
            let end = rest
                .find(|c: char| c.is_ascii_whitespace() || c == '>')
                .unwrap_or(rest.len());
            let value = &rest[..end];
            rest = &rest[end..];
            value
        };
        found.push((name, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the one anchor of a page whose heading is `heading`, where the
    /// labels `r` and `collapsed` name link targets.
    fn slug_of(heading: &str) -> String {
        let found = anchors(&format!("# {heading}\n\n[r]: a.md\n[collapsed]: b.md\n"));
        assert_eq!(found.len(), 1, "{found:?}");
        found.into_iter().next().unwrap_or_default()
    }

    #[test]
    fn an_underscore_that_is_no_emphasis_stays_in_the_fragment() {
        for (heading, fragment) in [
            ("foo__bar", "foo__bar"),
            (
                "A snake__case and a_b_c name",
                "a-snake__case-and-a_b_c-name",
            ),
            ("The __init__ method", "the-init-method"),
            ("A _b_c_ d", "a-b_c-d"),
            ("foo_ bar_", "foo_-bar_"),
            ("_one", "_one"),
            ("An \\_escaped\\_ word", "an-_escaped_-word"),
            (
                "A __strong _and_ emphasized__ word",
                "a-strong-and-emphasized-word",
            ),
            ("Use `__x__` and __y__", "use-__x__-and-y"),
        ] {
            assert_eq!(slug_of(heading), fragment, "{heading}");
        }
    }

    #[test]
    fn a_fence_inside_a_block_quote_or_a_list_item_hides_its_headings() {
        let page = "> ## Quoted\n>\n> ```\n> # Ghost\n> ```\n\n> > ~~~\n> > # Deep\n> > ~~~\n\n- ```\n  # Listed\n  ```\n\n> ```\n# After a quote\n\n- ```\n  code\n# After a list\n";
        let found = anchors(page);

        for anchor in ["quoted", "after-a-quote", "after-a-list"] {
            assert!(found.contains(anchor), "{anchor}: {found:?}");
        }
        for anchor in ["ghost", "deep", "listed"] {
            assert!(!found.contains(anchor), "{anchor}: {found:?}");
        }
    }

    /// Asserts that `page` has each anchor in `present` and none in `absent`.
    fn check(page: &str, present: &[&str], absent: &[&str]) {
        let found = anchors(page);
        for anchor in present {
            assert!(found.contains(*anchor), "{anchor} in {page:?}: {found:?}");
        }
        for anchor in absent {
            assert!(
                !found.contains(*anchor),
                "no {anchor} in {page:?}: {found:?}"
            );
        }
    }

    #[test]
    fn a_fence_ends_with_the_list_item_or_quote_that_holds_it() {
        check("- Item\n\n  ~~~\n  code\n# After\n", &["after"], &[]);
        check(
            "1. Item\n\n   ```\n   # In code\n   ```\n\n   ```\n   code\n## After ordered\n",
            &["after-ordered"],
            &["in-code"],
        );
        check(
            "- a\n  - b\n\n    ~~~\n    # Nested code\n  # Outer item heading\n",
            &["outer-item-heading"],
            &["nested-code"],
        );
        check(
            "> - Item\n>\n>   ~~~\n>   # Code in quoted item\n> # After in quote\n",
            &["after-in-quote"],
            &["code-in-quoted-item"],
        );
        check(
            "- Item\n\n  > ~~~\n  > # Quoted code in item\n  > ~~~\n  > ## Quoted in item\n",
            &["quoted-in-item"],
            &["quoted-code-in-item"],
        );
        check(
            "> ~~~\n> # Never closed\n\n## Outside the quote\n",
            &["outside-the-quote"],
            &["never-closed"],
        );
        check(
            "- ~~~\n  # Unclosed in item\n\nText\n\n## After the item\n",
            &["after-the-item"],
            &["unclosed-in-item"],
        );
        check(
            "~~~\n# Unclosed\n\n# Still code\n",
            &[],
            &["unclosed", "still-code"],
        );
    }

    #[test]
    fn a_setext_underline_follows_its_text_in_the_same_container() {
        check("Intro\n> ~~~\n> code\n> ~~~\n---\n", &[], &["intro"]);
        check("- Item\nlazy\n---\n", &[], &["item-lazy", "lazy", "item"]);
        check("- Title\n  -----\n", &["title"], &[]);
        check("- Title\n-----\n", &[], &["title"]);
        check("> Quoted title\n---\n", &[], &["quoted-title"]);
        check("> Quoted title\n> ---\n", &["quoted-title"], &[]);
    }

    #[test]
    fn an_indented_code_block_hides_heading_and_fence_lines() {
        check(
            "Text\n\n    # Not a heading\n    ~~~\n\n# Real\n",
            &["real"],
            &["not-a-heading"],
        );
        check(
            "- Item\n\n      # Code in item\n\n- Next\n",
            &[],
            &["code-in-item"],
        );
    }

    #[test]
    fn a_heading_in_a_list_item_or_quote_counts_and_one_in_an_html_block_does_not() {
        check(
            "- # Listed\n1. ## Numbered\n> ### Quoted\n- > #### Quoted in item\n",
            &["listed", "numbered", "quoted", "quoted-in-item"],
            &[],
        );
        check("<div>\n# Not in html\n</div>\n", &[], &["not-in-html"]);
        check(
            "<details>\n<summary>More</summary>\n\n## Inside details\n\n</details>\n",
            &["inside-details"],
            &[],
        );
        check("<!--\n# Commented out\n-->\n", &[], &["commented-out"]);
        check("<!--\n<a id=\"hidden\"></a>\n-->\n", &[], &["hidden"]);
        check("# Same\n## Same\n", &["same", "same-1"], &[]);
        check("<div id=\"box\">\n</div>\n", &["box"], &[]);
    }

    #[test]
    fn an_html_attribute_is_read_whole() {
        check(
            concat!(
                "<a id = \"release\"></a>\n\n",
                "<span title=\" id=phantom \"></span>\n\n",
                "<span id='single'></span> <span id=bare></span>\n\n",
                "<SPAN ID=\"upper\"></SPAN> <A NAME=\"named\"></A>\n\n",
                "<abbr name=\"abbreviation\">x</abbr>\n\n",
                "<span title=\"a>b\" id=\"after-gt\"></span>\n\n",
                "<span title=\"<b id=inner>\" id=\"outer\"></span>\n\n",
                "<span id=\"first\" id=\"second\"></span>\n\n",
                "<span data-id=\"data\" id=\"\"></span>\n",
            ),
            &[
                "release", "single", "bare", "upper", "named", "after-gt", "outer", "first",
            ],
            &["phantom", "abbreviation", "inner", "second", "data", ""],
        );
    }

    #[test]
    fn an_html_comment_hides_only_the_ids_inside_it() {
        check(
            "<div>\n<!-- note -->\n<span id=\"after\"></span>\n</div>\n",
            &["after"],
            &[],
        );
        check(
            "<div>\n<!-- <a id=\"inside\"></a> --><span id=\"same-line\"></span>\n</div>\n",
            &["same-line"],
            &["inside"],
        );
        check(
            "<div>\n<!--\n<span id=\"multi\"></span>\n-->\n<span id=\"later\"></span>\n</div>\n",
            &["later"],
            &["multi"],
        );
        check(
            "<!-- one --> <span id=\"after-block\"></span>\n<span id=\"next\"></span>\n",
            &["after-block", "next"],
            &[],
        );
        check(
            "Text <!-- <a id=\"quiet\"></a> --> and <a id=\"loud\"></a>.\n",
            &["loud"],
            &["quiet"],
        );
        check(
            "Text <!--\n<a id=\"wrapped\"></a> --> and <a id=\"shown\"></a>.\n",
            &["shown"],
            &["wrapped"],
        );
        check(
            "<div>\n<!--> <span id=\"empty\"></span>\n</div>\n",
            &["empty"],
            &[],
        );
    }

    #[test]
    fn a_heading_fragment_leaves_out_markup_and_keeps_code() {
        for (heading, fragment) in [
            ("The _emphasized_ word", "the-emphasized-word"),
            ("The *emphasized* word", "the-emphasized-word"),
            (
                "The **strong** and __strong__ words",
                "the-strong-and-strong-words",
            ),
            ("A snake_case name", "a-snake_case-name"),
            ("Use `--flag <value>` here", "use---flag-value-here"),
            ("Set `_private_` and `` a`b ``", "set-_private_-and-ab"),
            ("A <kbd>key</kbd> and 1 < 2", "a-key-and-1--2"),
            ("Tom &amp; Jerry", "tom--jerry"),
            (
                "A&nbsp;B &lt;C&gt; &quot;D&apos; caf&#233; &#xE9;t&#xe9;",
                "ab-c-d-caf\u{e9}-\u{e9}t\u{e9}",
            ),
            (
                "An &unknown; name, `&amp;` in code, and R&D; done",
                "an-unknown-name-amp-in-code-and-rd-done",
            ),
            ("A [ref link][r] heading", "a-ref-link-heading"),
            (
                "A [ref link][R] and a [collapsed][] one",
                "a-ref-link-and-a-collapsed-one",
            ),
            ("An item[0][none] index", "an-item0none-index"),
            ("An ![icon](i.png) heading", "an--heading"),
            ("A [direct](https://x.y) link", "a-direct-link"),
        ] {
            assert_eq!(slug_of(heading), fragment, "{heading}");
        }
    }
}
