//! A page's footnotes, numbered and placed as GitHub renders them.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use pulldown_cmark::{Event, Tag, TagEnd};
use unicase::UniCase;

/// The bytes that GitHub escapes in a footnote's label when it writes the
/// label into an `id`: all but letters, digits, and the characters an `href`
/// keeps.
const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'!')
    .remove(b'#')
    .remove(b'$')
    .remove(b'%')
    .remove(b'&')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')')
    .remove(b'*')
    .remove(b'+')
    .remove(b',')
    .remove(b'-')
    .remove(b'.')
    .remove(b'/')
    .remove(b':')
    .remove(b';')
    .remove(b'=')
    .remove(b'?')
    .remove(b'@')
    .remove(b'_')
    .remove(b'~');

/// The footnotes of a page's events.
///
/// A reference names a footnote when a definition has its label, compared in
/// any case as `CommonMark` folds a label; a label with a space or a tab names
/// none, and the first of two definitions with one label counts. Each
/// referenced footnote gets a number in the order of its first reference in
/// the source, a reference inside a footnote included. GitHub shows only the
/// referenced footnotes, after the rest of the page and in that order.
#[derive(Debug, Default)]
pub(crate) struct Footnotes {
    /// Each footnote's label as its definition writes it, and the definition's events.
    definitions: HashMap<UniCase<String>, (String, Range<usize>)>,
    /// The events of every definition, which the page shows only at its end.
    deferred: Vec<Range<usize>>,
    numbers: HashMap<UniCase<String>, usize>,
    /// The `fn-` and `fnref-` ids of the referenced footnotes.
    ids: HashSet<String>,
}

impl Footnotes {
    /// Reads the footnotes of `events`.
    pub(crate) fn read(events: &[Event<'_>]) -> Self {
        let mut footnotes = Self::default();
        let mut open: Option<(usize, String)> = None;
        for (index, event) in events.iter().enumerate() {
            match event {
                Event::Start(Tag::FootnoteDefinition(name)) if open.is_none() && valid(name) => {
                    open = Some((index, name.to_string()));
                }
                Event::End(TagEnd::FootnoteDefinition) => {
                    if let Some((start, name)) = open.take() {
                        footnotes.deferred.push(start..index + 1);
                        footnotes
                            .definitions
                            .entry(key(&name))
                            .or_insert((name, start..index + 1));
                    }
                }
                _ => {}
            }
        }
        let mut references: HashMap<UniCase<String>, usize> = HashMap::new();
        let mut written = Vec::new();
        for (index, event) in events.iter().enumerate() {
            let Event::FootnoteReference(name) = event else {
                continue;
            };
            let key = key(name);
            let Some((label, _)) = footnotes.definitions.get(&key).filter(|_| valid(name)) else {
                continue;
            };
            let label = utf8_percent_encode(label, ESCAPED).to_string();
            let next = footnotes.numbers.len() + 1;
            footnotes.numbers.entry(key.clone()).or_insert(next);
            let count = references.entry(key).or_default();
            *count += 1;
            written.push((
                index,
                if *count == 1 {
                    format!("fnref-{label}")
                } else {
                    format!("fnref-{label}-{count}")
                },
            ));
        }
        // A reference in a footnote that GitHub doesn't show still takes its number and its place
        // in the count, but it has no element and so no `id`.
        for (index, id) in written {
            if footnotes.shown(index) {
                footnotes.ids.insert(id);
            }
        }
        for (key, (label, _)) in &footnotes.definitions {
            if footnotes.numbers.contains_key(key) {
                let label = utf8_percent_encode(label, ESCAPED);
                footnotes.ids.insert(format!("fn-{label}"));
            }
        }
        footnotes
    }

    /// Whether GitHub shows the event at `index`: one outside every footnote
    /// definition, or one in a referenced footnote.
    fn shown(&self, index: usize) -> bool {
        !self.deferred.iter().any(|range| range.contains(&index))
            || self
                .definitions
                .iter()
                .any(|(key, (_, range))| range.contains(&index) && self.numbers.contains_key(key))
    }

    /// Returns the number of the footnote that a reference to `name` shows, or
    /// `None` when it names no footnote and shows as text.
    pub(crate) fn number(&self, name: &str) -> Option<usize> {
        valid(name).then(|| self.numbers.get(&key(name)).copied())?
    }

    /// Returns the `fn-` and `fnref-` ids that GitHub gives the referenced
    /// footnotes and their references.
    pub(crate) fn ids(&self) -> HashSet<String> {
        self.ids.clone()
    }

    /// Returns the indexes of the `len` events in the order GitHub shows them:
    /// the page without its footnote definitions, then each referenced
    /// footnote in number order.
    pub(crate) fn order(&self, len: usize) -> Vec<usize> {
        let mut hidden = vec![false; len];
        for range in &self.deferred {
            for index in range.clone() {
                hidden[index] = true;
            }
        }
        let mut order: Vec<usize> = (0..len).filter(|index| !hidden[*index]).collect();
        let mut shown: Vec<_> = self
            .definitions
            .iter()
            .filter_map(|(key, (_, range))| {
                self.numbers.get(key).map(|number| (*number, range.clone()))
            })
            .collect();
        shown.sort_by_key(|(number, _)| *number);
        for (_, range) in shown {
            order.extend(range);
        }
        order
    }
}

/// Whether `name` can be a footnote's label, which holds no space or tab.
fn valid(name: &str) -> bool {
    !name.is_empty() && !name.contains(char::is_whitespace)
}

/// Returns the key that a footnote's label matches by, folded to one case as
/// `CommonMark` folds a label, so `[^NOTE]` and `[^note]` name one footnote.
fn key(name: &str) -> UniCase<String> {
    UniCase::new(name.to_owned())
}
