//! The blocks of a markdown use case that can put something in scope: each paragraph, list item,
//! table row, code block and HTML block, with the headings it sits under. The Markdown parser
//! with GitHub tables decides where each block starts and ends, so a fence, list, quote or table
//! is read the way GitHub renders it.
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// One block of the use case.
#[derive(Debug)]
pub(crate) struct Block {
    /// The block's source text with its line breaks and runs of spaces as single spaces. A list
    /// item drops its marker and a quote its `>` marks; a table row keeps its pipes; a code
    /// block drops its fences.
    pub(crate) text: String,
    /// The inline code a paragraph or list item renders, in order. Backticks inside an HTML
    /// comment or escaped with a backslash don't render as code, so they aren't here.
    pub(crate) code: Vec<String>,
    /// The headings the block sits under, outermost first.
    pub(crate) headings: Vec<String>,
    /// What kind of block it is.
    pub(crate) kind: Kind,
}

/// The kinds of block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Paragraph,
    Item,
    Row,
    Code,
    Html,
}

/// A parsed use case: its blocks, and every heading it has.
pub(crate) struct Document {
    pub(crate) blocks: Vec<Block>,
    pub(crate) headings: Vec<String>,
}

/// `text` with every run of whitespace as one space, trimmed.
pub(crate) fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The source text of `range`, without the quote marks that start its later lines, collapsed.
fn source(text: &str, range: Range<usize>) -> String {
    let mut lines = text[range].lines();
    let mut out = lines.next().unwrap_or_default().to_owned();
    for line in lines {
        let mut line = line.trim_start();
        while let Some(rest) = line.strip_prefix('>') {
            line = rest.trim_start();
        }
        out.push(' ');
        out.push_str(line);
    }
    collapse(&out)
}

/// The block being read.
enum Reading {
    None,
    /// Inline text of a paragraph or list item, from the start of its first inline to the end of
    /// its last, and the inline code it renders.
    Inline(Kind, Option<Range<usize>>, Vec<String>),
    Heading(usize, Option<Range<usize>>),
    Code(String),
    Html(String),
    Table,
}

/// Splits a use case into its blocks, as a Markdown parser with GitHub tables reads it. A list
/// item's first paragraph is the item; a later paragraph in it, or text after a nested list, is a
/// paragraph. A table's header row names columns, so it isn't a block; each other row is. A
/// heading isn't a block, but every block under it records it.
pub(crate) fn parse(text: &str) -> Document {
    let mut reader = Reader {
        text,
        document: Document {
            blocks: Vec::new(),
            headings: Vec::new(),
        },
        stack: Vec::new(),
        items: Vec::new(),
        reading: Reading::None,
    };
    for (event, range) in Parser::new_ext(text, Options::ENABLE_TABLES).into_offset_iter() {
        if !reader.inside(&event, &range) {
            reader.next(&event, range);
        }
    }
    reader.flush();
    reader.document
}

/// The state of [`parse`] between events.
struct Reader<'t> {
    text: &'t str,
    document: Document,
    /// The headings the next block sits under, with their levels.
    stack: Vec<(usize, String)>,
    /// For each open list item, whether a block of its own text has started.
    items: Vec<bool>,
    reading: Reading,
}

impl Reader<'_> {
    /// Adds a block of `kind` under the current headings, if it has text.
    fn push(&mut self, kind: Kind, text: String, code: Vec<String>) {
        if !text.is_empty() {
            self.document.blocks.push(Block {
                text,
                code,
                headings: self.stack.iter().map(|(_, text)| text.clone()).collect(),
                kind,
            });
        }
    }

    /// Ends the paragraph or list item being read.
    fn flush(&mut self) {
        if let Reading::Inline(kind, Some(range), code) =
            std::mem::replace(&mut self.reading, Reading::None)
        {
            self.push(kind, source(self.text, range), code);
        }
    }

    /// The kind of the text block that starts now: the innermost open list item's first, or a
    /// paragraph.
    fn opened(&mut self) -> Kind {
        match self.items.last_mut() {
            Some(started) if !*started => {
                *started = true;
                Kind::Item
            }
            _ => Kind::Paragraph,
        }
    }

    /// Reads `event` into an open code block, HTML block, table or heading, and says whether it
    /// did.
    fn inside(&mut self, event: &Event<'_>, range: &Range<usize>) -> bool {
        match (&mut self.reading, event) {
            (Reading::Code(code), Event::Text(more)) => code.push_str(more),
            (Reading::Html(html), Event::Html(more)) => html.push_str(more),
            (Reading::Code(code), Event::End(TagEnd::CodeBlock)) => {
                let code = collapse(code);
                self.reading = Reading::None;
                self.push(Kind::Code, code, Vec::new());
            }
            (Reading::Html(html), Event::End(TagEnd::HtmlBlock)) => {
                let html = collapse(html);
                self.reading = Reading::None;
                self.push(Kind::Html, html, Vec::new());
            }
            (Reading::Table, Event::Start(Tag::TableRow)) => {
                self.push(Kind::Row, source(self.text, range.clone()), Vec::new());
            }
            (Reading::Table, Event::End(TagEnd::Table)) => self.reading = Reading::None,
            (Reading::Heading(level, span), Event::End(TagEnd::Heading(_))) => {
                let level = *level;
                let heading = span
                    .take()
                    .map(|span| source(self.text, span))
                    .unwrap_or_default();
                self.reading = Reading::None;
                self.stack.retain(|(above, _)| *above < level);
                self.stack.push((level, heading.clone()));
                self.document.headings.push(heading);
            }
            (Reading::Heading(_, span), _) => widen(span, range.clone()),
            (Reading::Code(_) | Reading::Html(_) | Reading::Table, _) => {}
            (Reading::None | Reading::Inline(..), _) => return false,
        }
        true
    }

    /// Reads `event` outside any code block, HTML block, table or heading.
    fn next(&mut self, event: &Event<'_>, range: Range<usize>) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                self.flush();
                self.reading = Reading::Heading(*level as usize, None);
            }
            Event::Start(Tag::CodeBlock(_)) => {
                self.flush();
                self.reading = Reading::Code(String::new());
            }
            Event::Start(Tag::HtmlBlock) => {
                self.flush();
                self.reading = Reading::Html(String::new());
            }
            Event::Start(Tag::Table(_)) => {
                self.flush();
                self.reading = Reading::Table;
            }
            Event::Start(Tag::Paragraph) => {
                self.flush();
                self.reading = Reading::Inline(self.opened(), None, Vec::new());
            }
            Event::Start(Tag::Item) => {
                self.flush();
                self.items.push(false);
            }
            Event::End(TagEnd::Item) => {
                self.flush();
                self.items.pop();
            }
            Event::End(TagEnd::Paragraph | TagEnd::List(_) | TagEnd::BlockQuote(_))
            | Event::Start(Tag::List(_) | Tag::BlockQuote(_))
            | Event::Rule => self.flush(),
            _ => {
                if matches!(self.reading, Reading::None) {
                    self.reading = Reading::Inline(self.opened(), None, Vec::new());
                }
                if let Reading::Inline(_, span, code) = &mut self.reading {
                    widen(span, range);
                    if let Event::Code(inline) = event {
                        code.push(collapse(inline));
                    }
                }
            }
        }
    }
}

/// Widens `span` to cover `range`.
fn widen(span: &mut Option<Range<usize>>, range: Range<usize>) {
    *span = Some(match span.take() {
        Some(span) => span.start.min(range.start)..span.end.max(range.end),
        None => range,
    });
}

/// The code spans in `text`: each run of backticks up to the next run of the same length.
pub(crate) fn code_spans(text: &str) -> Vec<String> {
    let mut spans = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let after = &rest[start..];
        let ticks = after.chars().take_while(|&c| c == '`').count();
        let body = &after[ticks..];
        let marker = "`".repeat(ticks);
        let Some(end) = find_run(body, &marker) else {
            break;
        };
        spans.push(body[..end].trim().to_owned());
        rest = &body[end + ticks..];
    }
    spans
}

/// Where a backtick run of exactly `marker`'s length starts in `text`.
fn find_run(text: &str, marker: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = text[from..].find(marker) {
        let at = from + found;
        let run = text[at..].chars().take_while(|&c| c == '`').count();
        if run == marker.len() {
            return Some(at);
        }
        from = at + run;
    }
    None
}
