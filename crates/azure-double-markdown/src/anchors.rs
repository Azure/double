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
    let mut html = Html::default();
    for event in parser(text) {
        match event {
            Event::Start(Tag::Heading { .. }) => heading = Some(String::new()),
            Event::End(TagEnd::Heading(_)) => {
                html.reset();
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
            Event::Html(text) | Event::InlineHtml(text) => html.read(&text, &mut found),
            Event::End(TagEnd::HtmlBlock | TagEnd::Paragraph) => html.reset(),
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
/// The state of the HTML tokenizer, after the WHATWG states that decide where a
/// tag, an attribute, or a comment starts and ends.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Data,
    TagOpen,
    EndTagOpen,
    TagName,
    BeforeAttributeName,
    AttributeName,
    AfterAttributeName,
    BeforeAttributeValue,
    Quoted(char),
    Unquoted,
    AfterQuoted,
    SelfClosing,
    Declaration,
    DeclarationDash,
    CommentStart,
    CommentStartDash,
    Comment,
    CommentEndDash,
    CommentEnd,
    CommentEndBang,
    Bogus,
}

/// Reads the HTML of a page and finds the `id` of each element and the `name`
/// of each `<a>` element, the way an HTML tokenizer reads tags and comments.
///
/// The state lasts from one piece of HTML to the next, so a tag or a comment
/// can span the lines of an HTML block, until [`Html::reset`] at the block's
/// end. A comment opens only between tags, so `<!--` in an attribute's value
/// opens none, while `-->` ends a comment wherever it is.
#[derive(Default)]
struct Html {
    state: State,
    end: bool,
    name: String,
    attributes: Vec<(String, String)>,
}

impl Html {
    /// Reads `html` and adds each anchor of an element it completes to `found`.
    fn read(&mut self, html: &str, found: &mut HashSet<String>) {
        for character in html.chars() {
            while !self.step(character, found) {}
        }
    }

    /// Drops any tag or comment left open where an HTML block or a paragraph ends.
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// Reads one character, and returns `false` when the new state must read it again.
    fn step(&mut self, character: char, found: &mut HashSet<String>) -> bool {
        match self.state {
            State::Data
            | State::TagOpen
            | State::EndTagOpen
            | State::Declaration
            | State::DeclarationDash
            | State::Bogus => self.markup(character),
            State::CommentStart
            | State::CommentStartDash
            | State::Comment
            | State::CommentEndDash
            | State::CommentEnd
            | State::CommentEndBang => {
                self.state = comment(self.state, character);
                true
            }
            _ => self.tag(character, found),
        }
    }

    /// Reads a character between tags, or at the start of a tag, a comment, or
    /// a bogus comment, which runs from `<!` or `<?` to the next `>`.
    fn markup(&mut self, character: char) -> bool {
        self.state = match (self.state, character) {
            (State::Data, '<') => State::TagOpen,
            (State::TagOpen, '!') => State::Declaration,
            (State::TagOpen, '/') => State::EndTagOpen,
            (State::TagOpen | State::EndTagOpen, _) if character.is_ascii_alphabetic() => {
                self.end = self.state == State::EndTagOpen;
                self.name.clear();
                self.attributes.clear();
                self.name.push(character.to_ascii_lowercase());
                State::TagName
            }
            (State::EndTagOpen | State::Bogus, '>') => State::Data,
            (State::TagOpen, '?') | (State::EndTagOpen | State::Bogus, _) => State::Bogus,
            (State::Declaration, '-') => State::DeclarationDash,
            (State::DeclarationDash, '-') => State::CommentStart,
            (State::TagOpen, _) => {
                self.state = State::Data;
                return false;
            }
            (State::Declaration | State::DeclarationDash, _) => {
                self.state = State::Bogus;
                return false;
            }
            _ => State::Data,
        };
        true
    }

    /// Reads a character inside a tag, after its `<` and the first letter of its name.
    fn tag(&mut self, character: char, found: &mut HashSet<String>) -> bool {
        let space = character.is_ascii_whitespace();
        self.state = match (self.state, character) {
            (
                State::BeforeAttributeName
                | State::AfterAttributeName
                | State::BeforeAttributeValue,
                _,
            ) if space => self.state,
            (State::TagName | State::AfterAttributeName | State::AfterQuoted, '/') => {
                State::SelfClosing
            }
            (
                State::TagName
                | State::AfterAttributeName
                | State::BeforeAttributeValue
                | State::Unquoted
                | State::AfterQuoted
                | State::SelfClosing,
                '>',
            ) => self.emit(found),
            (State::TagName | State::Unquoted | State::AfterQuoted, _) if space => {
                State::BeforeAttributeName
            }
            (State::TagName, _) => {
                self.name.push(character.to_ascii_lowercase());
                State::TagName
            }
            (State::AttributeName, _) if space => State::AfterAttributeName,
            (State::BeforeAttributeName | State::AttributeName, '/' | '>') => {
                self.state = State::AfterAttributeName;
                return false;
            }
            (State::BeforeAttributeName, '=') => {
                self.attributes.push((String::from("="), String::new()));
                State::AttributeName
            }
            (State::AttributeName | State::AfterAttributeName, '=') => State::BeforeAttributeValue,
            (State::AttributeName, _) => {
                if let Some((name, _)) = self.attributes.last_mut() {
                    name.push(character.to_ascii_lowercase());
                }
                State::AttributeName
            }
            (State::BeforeAttributeName | State::AfterAttributeName, _) => {
                self.attributes.push((String::new(), String::new()));
                self.state = State::AttributeName;
                return false;
            }
            (State::BeforeAttributeValue, '"' | '\'') => State::Quoted(character),
            (State::BeforeAttributeValue, _) => {
                self.state = State::Unquoted;
                return false;
            }
            (State::Quoted(quote), _) if character == quote => State::AfterQuoted,
            (State::Quoted(_) | State::Unquoted, _) => {
                if let Some((_, value)) = self.attributes.last_mut() {
                    value.push(character);
                }
                self.state
            }
            (State::AfterQuoted | State::SelfClosing, _) => {
                self.state = State::BeforeAttributeName;
                return false;
            }
            _ => State::Data,
        };
        true
    }
    /// Adds the anchors of the tag just completed to `found`: the `id` of a
    /// start tag, and the `name` of an `<a>` start tag. When a tag repeats an
    /// attribute, the first one counts.
    fn emit(&mut self, found: &mut HashSet<String>) -> State {
        if !self.end {
            let first = |key: &str| {
                self.attributes
                    .iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value.clone())
            };
            found.extend(first("id").filter(|value| !value.is_empty()));
            if self.name == "a" {
                found.extend(first("name").filter(|value| !value.is_empty()));
            }
        }
        State::Data
    }
}
/// Returns the state after `character` inside a comment, which a `-->` or a
/// `--!>` ends, and which `<!-->` and `<!--->` end as soon as they open.
fn comment(state: State, character: char) -> State {
    match (state, character) {
        (
            State::CommentStart
            | State::CommentStartDash
            | State::CommentEnd
            | State::CommentEndBang,
            '>',
        ) => State::Data,
        (State::CommentStart, '-') => State::CommentStartDash,
        (State::Comment | State::CommentEndBang, '-') => State::CommentEndDash,
        (State::CommentStartDash | State::CommentEndDash | State::CommentEnd, '-') => {
            State::CommentEnd
        }
        (State::CommentEnd, '!') => State::CommentEndBang,
        _ => State::Comment,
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
