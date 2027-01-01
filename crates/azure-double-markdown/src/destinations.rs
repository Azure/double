//! Where a page's links, images, reference definitions, and HTML sources point, read from the
//! whole page.

use std::collections::HashSet;

use pulldown_cmark::{Event, Tag, TagEnd};

use crate::{html::Html, parser};

/// Returns each link, image, reference definition, and HTML source or link of `text`.
///
/// Each destination comes with the number of the line where it starts, counted from 1. It may
/// be on a later line than its label. A URL of an HTML tag, from `src`, `href`, or `srcset`,
/// comes once for each line of the tag.
#[must_use]
pub fn destinations(text: &str) -> Vec<(usize, String)> {
    // Bytes, because the last byte of an event can be inside a character.
    let line = |at: usize| text.as_bytes()[..at].split(|&byte| byte == b'\n').count();
    let events = parser(text).into_offset_iter();
    let mut found: Vec<(usize, String)> = events
        .reference_definitions()
        .iter()
        .map(|(_, definition)| (line(definition.span.start), definition.dest.to_string()))
        .collect();
    let mut html = Html::default();
    let mut opened = 1;
    for (event, span) in events {
        match event {
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                found.push((line(span.start), dest_url.into_string()));
            }
            Event::Html(markup) | Event::InlineHtml(markup) => {
                if html.between_tags() {
                    opened = line(span.start);
                }
                html.read(&markup, &mut HashSet::new());
                let closed = line(span.start + span.len().saturating_sub(1));
                for url in html.take_sources() {
                    found.extend((opened..=closed).map(|number| (number, url.clone())));
                }
            }
            Event::End(TagEnd::HtmlBlock | TagEnd::Paragraph) => html.reset(),
            _ => {}
        }
    }
    found.sort();
    found
}
