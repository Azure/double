//! The fragment that a link can name in a Markdown file.

use std::collections::{HashMap, HashSet};

use pulldown_cmark::{Event, Tag, TagEnd};

use crate::{footnotes::Footnotes, html::Html, parser};

/// Returns each fragment that a link can name in a Markdown file.
///
/// A fragment is the slug of a heading, or an `id` of an HTML element or a
/// `name` of an `<a>` element. The page is read as `CommonMark`, so a heading
/// is an ATX heading (`#` to `######`) or a setext heading (text above `=` or
/// `-`) wherever `CommonMark` finds one, including in a list item or a block
/// quote, and a line in a code block or an HTML block is no heading.
#[must_use]
pub fn anchors(text: &str) -> HashSet<String> {
    read(text).0
}

/// A heading of a Markdown page, as [`headings`] finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// The number of the line the heading starts on, counted from 1: for a
    /// setext heading, its first line of text.
    pub line: usize,
    /// The heading's level, from 1 for `#` or a `=` underline to 6.
    pub level: usize,
    /// The fragment that links the heading, as [`anchors`] gives it; empty
    /// when the heading's text has no word character.
    pub anchor: String,
    /// The heading's text as a reader sees it.
    pub title: String,
}

/// Returns the headings of a Markdown page in the order the page shows them,
/// each with the anchor [`anchors`] gives it, from one reading of the page.
///
/// A heading is what [`anchors`] counts as one: ATX and setext headings
/// wherever `CommonMark` finds them, but not a heading with nothing in it.
/// Headings in a footnote come last, as the footnote is shown after the page.
#[must_use]
pub fn headings(text: &str) -> Vec<Heading> {
    read(text).1
}

/// Reads `text` once for its anchors and its headings.
fn read(text: &str) -> (HashSet<String>, Vec<Heading>) {
    let (events, spans): (Vec<_>, Vec<_>) = parser(text).into_offset_iter().unzip();
    let footnotes = Footnotes::read(&events);
    let mut found = footnotes.ids();
    let mut headings = Vec::new();
    let mut slugs = Slugs::default();
    // A heading's text, whether it holds anything at all, its line, and its level.
    let mut heading: Option<(String, bool, usize, usize)> = None;
    let mut images = 0_usize;
    let mut html = Html::default();
    // Headings take their anchors in the order GitHub shows them, footnotes last.
    for index in footnotes.order(events.len()) {
        let event = &events[index];
        if let Some((_, filled, ..)) = heading.as_mut()
            && !matches!(event, Event::End(TagEnd::Heading(_)))
        {
            *filled = true;
        }
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let line = text[..spans[index].start].matches('\n').count() + 1;
                heading = Some((String::new(), false, line, *level as usize));
            }
            Event::End(TagEnd::Heading(_)) => {
                html.reset();
                // A heading with nothing in it has no anchor, and GitHub doesn't count it.
                let Some((title, true, line, level)) = heading.take() else {
                    continue;
                };
                let anchor = slugs.unique(&slug(&title));
                if !anchor.is_empty() {
                    found.insert(anchor.clone());
                }
                headings.push(Heading {
                    line,
                    level,
                    anchor,
                    title,
                });
            }
            // A footnote reference shows the footnote's number, or its source when it names none.
            Event::FootnoteReference(name) => {
                if let Some((title, ..)) = heading.as_mut() {
                    match footnotes.number(name) {
                        Some(number) => title.push_str(&number.to_string()),
                        None => title.push_str(&text[spans[index].clone()]),
                    }
                }
            }
            // An image shows no text, so its description is no part of a slug.
            Event::Start(Tag::Image { .. }) => images += 1,
            Event::End(TagEnd::Image) => images -= 1,
            Event::Text(shown) | Event::Code(shown) if images == 0 => {
                if let Some((title, ..)) = heading.as_mut() {
                    title.push_str(shown);
                }
            }
            // HTML in an image's description is text in its `alt`, not an element.
            Event::Html(markup) | Event::InlineHtml(markup) if images == 0 => {
                html.read(markup, &mut found);
            }
            Event::End(TagEnd::HtmlBlock | TagEnd::Paragraph) => html.reset(),
            _ => {}
        }
    }
    (found, headings)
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
/// Unicode word character (a letter, a mark, a decimal digit, a connector such
/// as `_`, or a joiner) or `-`.
///
/// `title` holds the text of the heading's text and code spans, so markup
/// that a reader doesn't see is already gone: emphasis marks, a link's target,
/// the label of a reference link, HTML tags, and backslash escapes, while a
/// character reference is the character it names. [`Slugs`] makes a repeated
/// slug unique.
fn slug(title: &str) -> String {
    let mut slug = String::new();
    for character in title.chars() {
        if regex_syntax::is_word_character(character) || character == '-' {
            slug.extend(character.to_lowercase());
        } else if character == ' ' {
            slug.push('-');
        }
    }
    slug
}

/// The anchors a page's headings have taken, which make each new one unique.
#[derive(Default)]
struct Slugs {
    taken: HashSet<String>,
    repeats: HashMap<String, usize>,
}

impl Slugs {
    /// Returns `slug`, or, when a heading already took it, `slug` with the
    /// smallest `-1`, `-2`, and so on that no heading took, counting on from
    /// the last suffix that `slug` got. An HTML `id` takes no part.
    fn unique(&mut self, slug: &str) -> String {
        let mut anchor = slug.to_owned();
        if self.taken.contains(slug) {
            let repeats = self.repeats.entry(slug.to_owned()).or_default();
            while self.taken.contains(&anchor) {
                *repeats += 1;
                anchor = format!("{slug}-{repeats}");
            }
        }
        self.taken.insert(anchor.clone());
        anchor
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
    fn headings_give_each_heading_its_line_level_and_anchor() {
        let page = "# Guide\n\nSetext\n======\n\n```\n# Fenced\n```\n\nSetup\n-----\n\n## Setup\n\n> ### Quoted `code`\n";
        let found = headings(page);
        let shown: Vec<(usize, usize, &str, &str)> = found
            .iter()
            .map(|heading| {
                (
                    heading.line,
                    heading.level,
                    heading.anchor.as_str(),
                    heading.title.as_str(),
                )
            })
            .collect();

        assert_eq!(
            shown,
            [
                (1, 1, "guide", "Guide"),
                (3, 1, "setext", "Setext"),
                (10, 2, "setup", "Setup"),
                (13, 2, "setup-1", "Setup"),
                (15, 3, "quoted-code", "Quoted code"),
            ]
        );
        let anchors = anchors(page);
        for heading in &found {
            assert!(anchors.contains(&heading.anchor), "{heading:?}");
        }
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
    fn html_is_read_as_tags_and_comments_together() {
        check(
            "<div>\n<span title=\"<!--\" id=\"release\"></span>\n<span id=\"next\"></span>\n<!-- <span id=\"hidden\"></span> -->\n</div>\n",
            &["release", "next"],
            &["hidden"],
        );
        check(
            "Text <span title=\"<!--\" id=\"inline\"></span> and <a id=\"also\"></a>.\n",
            &["inline", "also"],
            &[],
        );
        check(
            "<div>\n<!-- <span title=\"-->\" id=\"cut\"></span> -->\n<span id=\"kept\"></span>\n</div>\n",
            &["kept"],
            &["cut"],
        );
        check(
            "<div>\n<span\nid=\"spanned\"></span>\n<span title=\"a\nb\" id=\"wrapped\"></span>\n</div>\n",
            &["spanned", "wrapped"],
            &[],
        );
        check(
            "<div>\n<!DOCTYPE x id=\"doc\"><span id=\"after-doc\"></span>\n<?pi <span id=\"in-pi\"> ?><span id=\"after-pi\"></span>\n</div>\n",
            &["after-doc", "after-pi"],
            &["doc", "in-pi"],
        );
        check(
            "<div>\n<!---> <span id=\"dashed\"></span>\n<!-- x --!> <span id=\"bang\"></span>\n</span id=\"closing\">\n</ 1 <span id=\"in-end\"><span id=\"after-end\"></span>\n</div>\n",
            &["dashed", "bang", "after-end"],
            &["closing", "in-end"],
        );
    }

    #[test]
    fn only_html_that_renders_as_an_element_names_an_anchor() {
        check(
            "An ![<span id=\"ghost\">icon</span>](icon.png) and <span id=\"beside\"></span>\n\n[![<a name=\"badge\">b</a>](b.png)](x.md) [<span id=\"in-link\">t</span>](x.md) `<span id=\"in-code\">`\n",
            &["beside", "in-link"],
            &["ghost", "badge", "in-code"],
        );
        check(
            "<div>\n<section id=\"kept\"></section><table><tr><td id=\"cell\"></td></tr></table>\n<abbr id=\"abbr\"></abbr><u id=\"underline\"></u><custom-element id=\"custom\"></custom-element><style id=\"style\"></style>\n</div>\n",
            &["kept", "cell"],
            &["abbr", "underline", "custom", "style"],
        );
    }

    /// Asserts that the anchors of `page` are exactly `expected`, the ids that
    /// GitHub's renderer gives the same page.
    fn exactly(page: &str, expected: &[&str]) {
        let mut found: Vec<_> = anchors(page).into_iter().collect();
        found.sort();
        let mut expected: Vec<_> = expected.iter().map(|anchor| (*anchor).to_owned()).collect();
        expected.sort();
        assert_eq!(found, expected, "{page:?}");
    }

    #[test]
    fn a_repeated_heading_takes_the_next_suffix_that_no_heading_took() {
        exactly(
            "# Setup\n\n# Setup-1\n\nSetup\n-----\n",
            &["setup", "setup-1", "setup-2"],
        );
        exactly(
            "# Setup\n\n# Setup\n\n# Setup-1\n",
            &["setup", "setup-1", "setup-1-1"],
        );
        exactly("# A-1\n\n# A\n\n# A\n", &["a-1", "a", "a-2"]);
        exactly(
            "# A\n\n# A-1\n\n# A\n\n# A\n\n# A-2\n",
            &["a", "a-1", "a-2", "a-3", "a-2-1"],
        );
        exactly(
            "# A-1\n\n# A-1\n\n# A\n\n# A\n",
            &["a-1", "a-1-1", "a", "a-2"],
        );
        exactly("# a-\n\n# a-\n\n# a\n\n# a\n", &["a-", "a--1", "a", "a-1"]);
        exactly(
            "# Setup\n\n# setup\n\n# SETUP\n",
            &["setup", "setup-1", "setup-2"],
        );
        // An HTML `id` takes no part in making a heading's anchor unique.
        exactly(
            "<span id=\"setup\"></span>\n\n# Setup\n\n# Setup\n",
            &["setup", "setup-1"],
        );
        exactly(
            "<span id=\"setup-1\"></span>\n\n# Setup\n\n# Setup\n",
            &["setup", "setup-1"],
        );
    }

    #[test]
    fn an_empty_heading_has_no_anchor_and_one_without_a_word_takes_a_suffix() {
        exactly("#\n\n# \n\n# A\n", &["a"]);
        exactly("#\n\n# ???\n\n# !!!\n", &["-1"]);
        exactly("# ???\n\n# -1\n\n# !!!\n", &["-1", "-2"]);
        exactly(
            "# <span></span>\n\n# ![x](y.png)\n\n# `  `\n\n# ???\n",
            &["-1", "--", "-2"],
        );
        exactly("???\n===\n\n???\n---\n", &["-1"]);
        exactly("# -\n\n# _\n\n# --\n", &["-", "_", "--"]);
    }

    #[test]
    fn a_slug_keeps_unicode_word_characters_as_github_does() {
        for (heading, fragment) in [
            ("Café", "café"),
            ("ÉCOLE", "école"),
            ("日本語", "日本語"),
            ("Straße", "straße"),
            ("İstanbul", "i\u{307}stanbul"),
            ("ΣΑΣ", "σασ"),
            ("ẞ", "ß"),
            ("x\u{301}y", "x\u{301}y"),
            ("\u{301}", "\u{301}"),
            ("٣ ३", "٣-३"),
            ("𝟘", "𝟘"),
            ("Ⅻ", "ⅻ"),
            ("ʰa", "ʰa"),
            ("a‿b", "a‿b"),
            ("a＿b", "a＿b"),
            ("aⒶb", "aⓐb"),
            ("a\u{200d}b", "a\u{200d}b"),
            ("a\u{20dd}b", "a\u{20dd}b"),
            ("½ ² ①", "--"),
            ("a\u{200b}b", "ab"),
            ("a\tb", "ab"),
            ("a\u{a0}b", "ab"),
            ("a\u{3000}b", "ab"),
            ("a·b", "ab"),
            (":rocket: Launch", "rocket-launch"),
            ("🚀 Launch", "-launch"),
            ("see https://example.com/x", "see-httpsexamplecomx"),
            ("x <!-- c --> y", "x--y"),
        ] {
            assert_eq!(slug_of(heading), fragment, "{heading}");
        }
    }

    #[test]
    fn a_footnote_reference_in_a_heading_is_its_number() {
        exactly(
            "Text[^b] and[^a].\n\n# A[^a]\n\n# B[^z]\n\n# C[^c]\n\n# D[^b]\n\n[^a]: x\n[^b]: y\n[^c]: z\n",
            &[
                "a2",
                "bz",
                "c3",
                "d1",
                "fn-a",
                "fn-b",
                "fn-c",
                "fnref-a",
                "fnref-a-2",
                "fnref-b",
                "fnref-b-2",
                "fnref-c",
            ],
        );
        // A reference inside a footnote counts in source order, even in one that no reference shows.
        exactly(
            "Body[^b].\n\n[^a]: A\n\n[^b]: B[^a] and[^c]\n\n[^c]: C\n\n# H[^a][^b][^c]\n",
            &[
                "fn-a",
                "fn-b",
                "fn-c",
                "fnref-a",
                "fnref-a-2",
                "fnref-b",
                "fnref-b-2",
                "fnref-c",
                "fnref-c-2",
                "h213",
            ],
        );
        exactly(
            "Body.\n\n[^u]: see[^b]\n\n[^b]: B\n\n    # In b\n",
            &["fn-b", "in-b"],
        );
        // The hidden reference still counts, so the shown one is the second.
        exactly(
            "[^u]: see[^b]\n\nBody[^b].\n\n[^b]: B\n",
            &["fn-b", "fnref-b-2"],
        );
    }

    #[test]
    fn a_footnote_shows_after_the_page_and_only_when_referenced() {
        exactly(
            "Ref[^n].\n\n[^n]: Note\n\n    # A\n\n# A\n\n# A-1\n",
            &["a", "a-1", "a-2", "fn-n", "fnref-n"],
        );
        exactly(
            "# Same\n\nRef[^2] and[^1].\n\n[^1]: one\n\n    # Same\n\n[^2]: two\n\n    # Same\n\n# Same\n",
            &[
                "fn-1", "fn-2", "fnref-1", "fnref-2", "same", "same-1", "same-2", "same-3",
            ],
        );
        exactly("[^u]: Note\n\n    # Unreferenced\n\n# After\n", &["after"]);
    }

    #[test]
    fn a_footnote_id_holds_its_definition_label_escaped_as_an_href() {
        exactly(
            "A[^a&b] [^a'b] [^a<b] [^\u{e9}] [^a%20b] [^a\"b] [^NOTE].\n\n[^a&b]: 1\n[^a'b]: 2\n[^a<b]: 3\n[^\u{e9}]: 4\n[^a%20b]: 5\n[^a\"b]: 6\n[^NoTe]: 7\n",
            &[
                "fn-%C3%A9",
                "fn-NoTe",
                "fn-a%20b",
                "fn-a%22b",
                "fn-a%3Cb",
                "fn-a&b",
                "fn-a'b",
                "fnref-%C3%A9",
                "fnref-NoTe",
                "fnref-a%20b",
                "fnref-a%22b",
                "fnref-a%3Cb",
                "fnref-a&b",
                "fnref-a'b",
            ],
        );
        // GitHub keeps the rest of ASCII punctuation and escapes these, as an href does.
        exactly(
            "A[^a\\b] [^a^b] [^a`b] [^a|b] [^a{b}] [^a>b] [^a#$()*+,:;=?@~b].\n\n[^a\\b]: 1\n[^a^b]: 2\n[^a`b]: 3\n[^a|b]: 4\n[^a{b}]: 5\n[^a>b]: 6\n[^a#$()*+,:;=?@~b]: 7\n",
            &[
                "fn-a#$()*+,:;=?@~b",
                "fn-a%3Eb",
                "fn-a%5Cb",
                "fn-a%5Eb",
                "fn-a%60b",
                "fn-a%7Bb%7D",
                "fn-a%7Cb",
                "fnref-a#$()*+,:;=?@~b",
                "fnref-a%3Eb",
                "fnref-a%5Cb",
                "fnref-a%5Eb",
                "fnref-a%60b",
                "fnref-a%7Bb%7D",
                "fnref-a%7Cb",
            ],
        );
    }

    #[test]
    fn a_label_matches_its_definition_in_any_case_as_github_folds_it() {
        exactly(
            "# Case[^NOTE]\n\n[^note]: Body.\n",
            &["case1", "fn-note", "fnref-note"],
        );
        exactly(
            "Text[^NOTE] and[^other] and[^note].\n\n# A[^note]\n\n# B[^Other]\n\n[^note]: x\n[^OTHER]: y\n",
            &[
                "a1",
                "b2",
                "fn-OTHER",
                "fn-note",
                "fnref-OTHER",
                "fnref-OTHER-2",
                "fnref-note",
                "fnref-note-2",
                "fnref-note-3",
            ],
        );
        exactly(
            "# A[^STRASSE]\n\n# B[^stra\u{df}e]\n\n[^stra\u{df}e]: x\n",
            &[
                "a1",
                "b1",
                "fn-stra%C3%9Fe",
                "fnref-stra%C3%9Fe",
                "fnref-stra%C3%9Fe-2",
            ],
        );
        exactly("# A[^\u{1e9e}]\n\n[^ss]: x\n", &["a1", "fn-ss", "fnref-ss"]);
        exactly(
            "# A[^x]\n\n[^x]: one\n[^X]: two\n",
            &["a1", "fn-x", "fnref-x"],
        );
        exactly(
            "# A[^1][^2]\n\n# B [^1]\n\n[^2]: y\n[^1]: x\n",
            &[
                "a12",
                "b-1",
                "fn-1",
                "fn-2",
                "fnref-1",
                "fnref-1-2",
                "fnref-2",
            ],
        );
        // A label with a space or a tab names no footnote.
        exactly("# A[^a b]\n\n# B[^a  b]\n\n[^a b]: x\n", &["aa-b", "ba--b"]);
        exactly("# A[^a\tb]\n\n[^a\tb]: x\n", &["aab"]);
        // A reference link's label folds the same way, and one with no definition is text.
        exactly(
            "# A [t][REF]\n\n# B [t][Missing]\n\n[ref]: a.md\n",
            &["a-t", "b-tmissing"],
        );
        exactly(
            "# A [t][STRASSE]\n\n# B [t][a   b]\n\n[stra\u{df}e]: a.md\n[a b]: b.md\n",
            &["a-t", "b-t"],
        );
    }

    #[test]
    fn an_id_is_an_anchor_decoded_and_in_lowercase() {
        check(
            "<div>\n<span id=\"Upper\"></span><span id=\"a&amp;b\"></span><span id=\"literal%+A\"></span><span id=\"e&ampf\"></span><a NAME=\"&Eacute;cole\"></a>\n</div>\n",
            &[
                "Upper",
                "upper",
                "a&b",
                "literal%+A",
                "literal%+a",
                "e&ampf",
                "\u{c9}cole",
                "\u{e9}cole",
            ],
            &["a&amp;b", "UPPER"],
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
