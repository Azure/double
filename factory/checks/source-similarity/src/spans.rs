//! Finds runs of significant lines that a source file and a reference file share.

use crate::tree::{File, Line};
use serde::Serialize;
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

/// How the lines of a span compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Every line is identical, including its whitespace.
    Exact,
    /// Every line is identical once whitespace runs are collapsed, and at least one differs
    /// before that.
    Normalized,
}

/// Where a span lies in one file. `start` and `end` are the 1-based numbers of its first and
/// last significant lines.
#[derive(Debug, Serialize)]
pub struct Location {
    file: String,
    start: usize,
    end: usize,
}

/// A span of significant lines that appears in both a source file and a reference file.
#[derive(Debug, Serialize)]
pub struct Span {
    kind: Kind,
    /// The number of significant lines in the span.
    lines: usize,
    source: Location,
    reference: Location,
}

/// Every window of `size` consecutive significant lines in the reference files, by the hash of
/// its normalized text.
#[derive(Debug)]
pub struct Index<'a> {
    files: &'a [File],
    size: usize,
    windows: HashMap<u64, Vec<(usize, usize)>>,
}

impl<'a> Index<'a> {
    /// Indexes the reference files. `size` must be at least 1.
    pub fn new(files: &'a [File], size: usize) -> Self {
        let mut windows: HashMap<u64, Vec<(usize, usize)>> = HashMap::new();
        for (file, reference) in files.iter().enumerate() {
            for (start, window) in reference.lines.windows(size).enumerate() {
                windows.entry(key(window)).or_default().push((file, start));
            }
        }
        Self {
            files,
            size,
            windows,
        }
    }

    /// Returns every longest span `source` shares with a reference file, with at least the
    /// index's window size. A span that extends a longer shared run is reported once, as the
    /// whole run.
    pub fn spans(&self, source: &File) -> Vec<Span> {
        let lines = &source.lines;
        let mut spans = Vec::new();
        for (start, window) in lines.windows(self.size).enumerate() {
            let Some(found) = self.windows.get(&key(window)) else {
                continue;
            };
            for &(file, at) in found {
                let reference = &self.files[file];
                let other = &reference.lines;
                if !same(window, &other[at..at + self.size])
                    || (start > 0 && at > 0 && lines[start - 1].normal == other[at - 1].normal)
                {
                    // A hash collision, or a window inside a run that began earlier.
                    continue;
                }
                let length = self.size
                    + lines[start + self.size..]
                        .iter()
                        .zip(&other[at + self.size..])
                        .take_while(|(mine, theirs)| mine.normal == theirs.normal)
                        .count();
                let mine = &lines[start..start + length];
                let theirs = &other[at..at + length];
                let exact = mine.iter().zip(theirs).all(|(a, b)| a.raw == b.raw);
                spans.push(Span {
                    kind: if exact { Kind::Exact } else { Kind::Normalized },
                    lines: length,
                    source: location(source, mine),
                    reference: location(reference, theirs),
                });
            }
        }
        spans.sort_by(|a, b| {
            (a.source.start, &a.reference.file, a.reference.start).cmp(&(
                b.source.start,
                &b.reference.file,
                b.reference.start,
            ))
        });
        spans
    }
}

fn key(window: &[Line]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for line in window {
        line.normal.hash(&mut hasher);
    }
    hasher.finish()
}

fn same(a: &[Line], b: &[Line]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.normal == b.normal)
}

fn location(file: &File, lines: &[Line]) -> Location {
    Location {
        file: file.name.clone(),
        start: lines.first().map_or(0, |line| line.number),
        end: lines.last().map_or(0, |line| line.number),
    }
}
