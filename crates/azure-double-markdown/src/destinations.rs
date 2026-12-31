//! Where a page's links, images, and reference definitions point, read from the whole page.

use pulldown_cmark::{Event, Tag};

use crate::parser;

/// Returns the destination of each link, image, and reference definition of `text`, with the
/// number of the line where it starts, counted from 1. A destination may be on a later line than
/// its label.
#[must_use]
pub fn destinations(text: &str) -> Vec<(usize, String)> {
    let line = |at: usize| text[..at].matches('\n').count() + 1;
    let events = parser(text).into_offset_iter();
    let mut found: Vec<(usize, String)> = events
        .reference_definitions()
        .iter()
        .map(|(_, definition)| (line(definition.span.start), definition.dest.to_string()))
        .collect();
    found.extend(events.filter_map(|(event, span)| match event {
        Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
            Some((line(span.start), dest_url.into_string()))
        }
        _ => None,
    }));
    found.sort();
    found
}
