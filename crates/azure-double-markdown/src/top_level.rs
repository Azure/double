//! The headings and paragraphs of a page that no other block holds.

use pulldown_cmark::{Event, Tag};

use crate::parser;

/// A heading or a paragraph as the page writes it, from its first character
/// after any indentation, as [`top_level`] finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block<'t> {
    /// An ATX heading with its `#` marks, or a setext heading with its underline.
    Heading(&'t str),
    /// A paragraph, with every line of it.
    Paragraph(&'t str),
}

/// Returns the headings and paragraphs of a page that no other block holds, in
/// the page's order.
///
/// Text in a block quote, a list, a table, a footnote, a code block, or an HTML
/// block is left out, and so are an HTML comment that starts its line and a link
/// reference definition. HTML inside a paragraph stays in its text.
#[must_use]
pub fn top_level(text: &str) -> Vec<Block<'_>> {
    let mut blocks = Vec::new();
    let mut depth = 0_usize;
    for (event, range) in parser(text).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                match tag {
                    Tag::Heading { .. } if depth == 0 => {
                        blocks.push(Block::Heading(&text[range]));
                    }
                    Tag::Paragraph if depth == 0 => blocks.push(Block::Paragraph(&text[range])),
                    _ => {}
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_headings_and_paragraphs_outside_other_blocks_are_top_level() {
        for hidden in [
            "<!--\nHidden.\n\n# Hidden\n-->",
            "<!-- Hidden. -->",
            "<div>\nHidden.\n</div>",
            "<pre>\nHidden.\n\n# Hidden\n</pre>",
            "> Hidden.\n>\n> # Hidden",
            "> Hidden.\nLazy line.",
            "- Hidden.\n\n  # Hidden",
            "1. Hidden.\n\n   Hidden.",
            "```\nHidden.\n\n# Hidden\n```",
            "    Hidden.",
            "| Hidden |\n|---|\n| Hidden |",
            "[^note]: Hidden.\n\n    Hidden.",
            "[hidden]: # (Hidden.)",
        ] {
            let page = format!("# One\n\n{hidden}\n\nTwo\nlines.\n\n  Three\n---\n");
            let found: Vec<Block<'_>> = top_level(&page)
                .into_iter()
                .map(|block| match block {
                    Block::Heading(text) => Block::Heading(text.trim_end()),
                    Block::Paragraph(text) => Block::Paragraph(text.trim_end()),
                })
                .collect();
            assert_eq!(
                found,
                [
                    Block::Heading("# One"),
                    Block::Paragraph("Two\nlines."),
                    Block::Heading("Three\n---"),
                ],
                "{hidden}"
            );
        }
    }
}
