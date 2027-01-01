//! The HTML of a Markdown page, read the way an HTML tokenizer reads it, for the
//! `id`s and `name`s that a link's fragment can name.

use std::collections::HashSet;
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
pub(crate) struct Html {
    state: State,
    end: bool,
    name: String,
    attributes: Vec<(String, String)>,
    sources: Vec<String>,
}

impl Html {
    /// Reads `html` and adds each anchor of an element it completes to `found`.
    pub(crate) fn read(&mut self, html: &str, found: &mut HashSet<String>) {
        for character in html.chars() {
            while !self.step(character, found) {}
        }
    }

    /// Takes the URLs of the `src`, `href`, and `srcset` attributes of the start tags completed
    /// so far.
    pub(crate) fn take_sources(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sources)
    }

    /// Whether no tag, comment, or declaration is open.
    pub(crate) fn between_tags(&self) -> bool {
        self.state == State::Data
    }

    /// Drops any tag or comment left open where an HTML block or a paragraph ends.
    pub(crate) fn reset(&mut self) {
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
    /// start tag whose element GitHub keeps with its `id`, and the `name` of an
    /// `<a>` start tag. When a tag repeats an attribute, the first one counts.
    /// Each value has its character references decoded, and is an anchor both
    /// as written and in lowercase, the form GitHub writes it in.
    fn emit(&mut self, found: &mut HashSet<String>) -> State {
        let first = |key: &str| {
            self.attributes
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| referenced(value))
        };
        if !self.end {
            self.sources.extend(first("src"));
            self.sources.extend(first("href"));
            if let Some(set) = first("srcset") {
                self.sources
                    .extend(candidates(&set).into_iter().map(str::to_owned));
            }
        }
        if !self.end && KEPT.contains(&self.name.as_str()) {
            let mut values = vec![first("id")];
            if self.name == "a" {
                values.push(first("name"));
            }
            for value in values
                .into_iter()
                .flatten()
                .filter(|value| !value.is_empty())
            {
                found.insert(value.to_lowercase());
                found.insert(value);
            }
        }
        State::Data
    }
}

/// Returns the URL of each candidate of a `srcset`, as HTML splits it. A URL runs to the next
/// space, so it can hold commas, and a comma at its end ends the candidate. Otherwise its
/// descriptors run to the next comma outside parentheses.
fn candidates(set: &str) -> Vec<&str> {
    let mut urls = Vec::new();
    let mut rest = set;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            return urls;
        }
        let end = rest
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(rest.len());
        let (url, after) = rest.split_at(end);
        urls.push(url.trim_end_matches(','));
        rest = after;
        if !url.ends_with(',') {
            let mut open = false;
            let comma = rest.find(|c| {
                open = match c {
                    '(' => true,
                    ')' => false,
                    _ => open,
                };
                c == ',' && !open
            });
            rest = &rest[comma.unwrap_or(rest.len())..];
        }
    }
}

/// The elements that GitHub keeps, with their `id`, when it renders a page.
/// It removes any other element's tags, so their `id` names nothing.
const KEPT: &[&str] = &[
    "a",
    "b",
    "blockquote",
    "br",
    "code",
    "dd",
    "del",
    "details",
    "div",
    "dl",
    "dt",
    "em",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "mark",
    "ol",
    "p",
    "picture",
    "pre",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "section",
    "source",
    "span",
    "strike",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "tt",
    "ul",
    "var",
    "video",
];

/// The named character references that HTML reads without their `;`.
const LEGACY: &[&str] = &[
    "AElig", "AMP", "Aacute", "Acirc", "Agrave", "Aring", "Atilde", "Auml", "COPY", "Ccedil",
    "ETH", "Eacute", "Ecirc", "Egrave", "Euml", "GT", "Iacute", "Icirc", "Igrave", "Iuml", "LT",
    "Ntilde", "Oacute", "Ocirc", "Ograve", "Oslash", "Otilde", "Ouml", "QUOT", "REG", "THORN",
    "Uacute", "Ucirc", "Ugrave", "Uuml", "Yacute", "aacute", "acirc", "acute", "aelig", "agrave",
    "amp", "aring", "atilde", "auml", "brvbar", "ccedil", "cedil", "cent", "copy", "curren", "deg",
    "divide", "eacute", "ecirc", "egrave", "eth", "euml", "frac12", "frac14", "frac34", "gt",
    "iacute", "icirc", "iexcl", "igrave", "iquest", "iuml", "laquo", "lt", "macr", "micro",
    "middot", "nbsp", "not", "ntilde", "oacute", "ocirc", "ograve", "ordf", "ordm", "oslash",
    "otilde", "ouml", "para", "plusmn", "pound", "quot", "raquo", "reg", "sect", "shy", "sup1",
    "sup2", "sup3", "szlig", "thorn", "times", "uacute", "ucirc", "ugrave", "uml", "uuml",
    "yacute", "yen", "yuml",
];

/// The characters that HTML reads `&#128;` to `&#159;` as, from Windows-1252;
/// a zero keeps the code point.
const WINDOWS_1252: [u32; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC,
    0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

/// Returns an attribute's `value` with its character references decoded the
/// way HTML decodes them in an attribute: a numeric reference with or without
/// its `;`, a named reference with its `;`, and a legacy named reference such
/// as `&amp` without it, unless a letter, a digit, or `=` follows it.
fn referenced(value: &str) -> String {
    let mut decoded = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        decoded.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        if let Some((character, after)) = numeric(rest) {
            decoded.push(character);
            rest = after;
            continue;
        }
        let run = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        if rest[run..].starts_with(';')
            && let Some(character) = named(&rest[..run])
        {
            decoded.push_str(&character);
            rest = &rest[run + 1..];
            continue;
        }
        let legacy = LEGACY
            .iter()
            .filter(|name| rest[..run].starts_with(**name))
            .max_by_key(|name| name.len());
        match legacy {
            Some(name)
                if !rest[name.len()..]
                    .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '=') =>
            {
                decoded.push_str(&named(name).unwrap_or_default());
                rest = &rest[name.len()..];
            }
            _ => decoded.push('&'),
        }
    }
    decoded.push_str(rest);
    decoded
}

/// Returns the character of the numeric reference that `rest` starts with
/// after its `&`, and the text after it, as HTML reads it.
fn numeric(rest: &str) -> Option<(char, &str)> {
    let rest = rest.strip_prefix('#')?;
    let (radix, rest) = match rest.strip_prefix(['x', 'X']) {
        Some(rest) => (16, rest),
        None => (10, rest),
    };
    let end = rest
        .find(|c: char| !c.is_digit(radix))
        .unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    let point = rest[..end]
        .chars()
        .try_fold(0_u32, |point, digit| {
            point
                .checked_mul(radix)?
                .checked_add(digit.to_digit(radix)?)
        })
        .unwrap_or(u32::MAX);
    let point = match point {
        0x80..=0x9F => match WINDOWS_1252[(point - 0x80) as usize] {
            0 => point,
            mapped => mapped,
        },
        _ => point,
    };
    let character = match point {
        0 => '\u{FFFD}',
        point => char::from_u32(point).unwrap_or('\u{FFFD}'),
    };
    Some((
        character,
        rest[end..].strip_prefix(';').unwrap_or(&rest[end..]),
    ))
}

/// Returns the text that the named reference `&name;` stands for, from the
/// table that `pulldown-cmark` reads Markdown's references with, or `None`
/// when no reference has that name.
fn named(name: &str) -> Option<String> {
    let reference = format!("&{name};");
    let text: String = pulldown_cmark::Parser::new(&reference)
        .filter_map(|event| match event {
            pulldown_cmark::Event::Text(text) => Some(text.into_string()),
            _ => None,
        })
        .collect();
    (text != reference).then_some(text)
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

    #[test]
    fn a_character_reference_in_a_value_is_read_as_html_reads_it() {
        for (value, decoded) in [
            ("a&amp;b", "a&b"),
            ("c&#x41;d", "cAd"),
            ("p&#65q", "pAq"),
            ("r&#x80;s", "r\u{20AC}s"),
            ("x&amp y", "x& y"),
            ("e&ampf", "e&ampf"),
            ("g&amp=h", "g&amp=h"),
            ("n&lt;m", "n<m"),
            ("&notin; &notit;", "\u{2209} &notit;"),
            ("&copy2026", "&copy2026"),
            ("&copy 2026", "\u{a9} 2026"),
            ("&unknown; &#; &#x;", "&unknown; &#; &#x;"),
            ("&#0;&#xD800;&#99999999999;", "\u{FFFD}\u{FFFD}\u{FFFD}"),
            ("literal%+A", "literal%+A"),
        ] {
            assert_eq!(referenced(value), decoded, "{value}");
        }
    }
}
