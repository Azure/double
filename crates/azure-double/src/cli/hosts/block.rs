//! The block of entries `azure-double hosts` keeps in a hosts file, as bytes in and bytes out.
//!
//! A hosts file maps names to addresses, one address and its names on each line, with `#`
//! starting a comment. The block is a run of lines between a `BEGIN` comment and an `END`
//! comment. Everything outside it belongs to the system or to a person, so every function here
//! leaves those bytes as they are, including a byte order mark, the line endings, and a last line
//! without a line ending. Removing the block gives back the file it was added to, byte for byte.

/// The comment that starts the block.
const BEGIN: &str = "# BEGIN azure-double hosts";

/// The comment that starts a block added to a file whose last line had no line ending. The block
/// starts with a line ending of its own, which removing the block removes too.
const BEGIN_AFTER_BREAK: &str =
    "# BEGIN azure-double hosts (a line break was added before this line)";

/// The comment after the block's note, which says where the block comes from.
const NOTE: &str =
    "# Written by azure-double hosts apply. Run azure-double hosts remove to take it out.";

/// The comment that ends the block.
const END: &str = "# END azure-double hosts";

/// The UTF-8 byte order mark, which Windows editors may put at the start of a file.
const BOM: &[u8] = b"\xEF\xBB\xBF";

/// One line of the block: an address and the name it answers for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) address: String,
    pub(super) name: String,
}

/// A line outside the block that maps a name in the block to another address. A resolver may
/// return that address instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Conflict {
    /// The line's number, counting from 1.
    pub(super) line: usize,
    pub(super) address: String,
    pub(super) name: String,
}

/// Why a file can't be changed safely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    /// The file is UTF-16 or holds a NUL byte, so its lines can't be found byte by byte.
    Encoding,
    /// The file has a `BEGIN` comment without an `END` comment after it, or an `END` without a
    /// `BEGIN`.
    Incomplete,
    /// The file has more than one `BEGIN` or `END` comment.
    Duplicated,
}

/// The entries in the file's block, in order, or none when the file has no block.
pub(super) fn entries(file: &[u8]) -> Result<Vec<Entry>, Refusal> {
    let Some(block) = find(file)? else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for line in lines(file).filter(|line| line.start > block.start && line.next < block.end) {
        let text = String::from_utf8_lossy(line.text);
        let mut words = text
            .split('#')
            .next()
            .unwrap_or_default()
            .split_ascii_whitespace();
        if let Some(address) = words.next() {
            entries.extend(words.map(|name| Entry {
                address: address.to_owned(),
                name: name.to_owned(),
            }));
        }
    }
    Ok(entries)
}

/// The file with a block that holds `entries`, or without a block when `entries` is empty. An
/// existing block is replaced where it is; a new one is added at the end. The block's line
/// endings match the file's: CRLF when the file has any, LF when it has only LF, and the
/// platform's own in a file with no line ending.
pub(super) fn apply(file: &[u8], entries: &[Entry]) -> Result<Vec<u8>, Refusal> {
    let Some(block) = find(file)? else {
        if entries.is_empty() {
            return Ok(file.to_vec());
        }
        let eol = line_ending(file);
        let after_break = !file.is_empty() && !file.ends_with(b"\n");
        let mut out = file.to_vec();
        if after_break {
            out.extend_from_slice(eol);
        }
        render(&mut out, after_break, entries, eol, true);
        return Ok(out);
    };
    if entries.is_empty() {
        let mut start = block.start;
        if block.after_break && block.end == file.len() && file[..start].ends_with(block.eol) {
            start -= block.eol.len();
        }
        return Ok([&file[..start], &file[block.end..]].concat());
    }
    let mut out = file[..block.start].to_vec();
    render(
        &mut out,
        block.after_break,
        entries,
        block.eol,
        block.ends_line,
    );
    out.extend_from_slice(&file[block.end..]);
    Ok(out)
}

/// The file without its block.
pub(super) fn remove(file: &[u8]) -> Result<Vec<u8>, Refusal> {
    apply(file, &[])
}

/// Each line outside the block that maps a name in `entries` to another address.
pub(super) fn conflicts(file: &[u8], entries: &[Entry]) -> Vec<Conflict> {
    let block = find(file).ok().flatten();
    let mut conflicts = Vec::new();
    for (number, line) in lines(file).enumerate() {
        if block
            .as_ref()
            .is_some_and(|block| line.start >= block.start && line.start < block.end)
        {
            continue;
        }
        let text = String::from_utf8_lossy(line.text);
        let mut words = text
            .split('#')
            .next()
            .unwrap_or_default()
            .split_ascii_whitespace();
        let Some(address) = words.next() else {
            continue;
        };
        for name in words {
            if entries
                .iter()
                .any(|entry| entry.name.eq_ignore_ascii_case(name) && entry.address != address)
            {
                conflicts.push(Conflict {
                    line: number + 1,
                    address: address.to_owned(),
                    name: name.to_owned(),
                });
            }
        }
    }
    conflicts
}

/// Where a block is in a file.
struct Block {
    /// The offset of the `BEGIN` comment, after a byte order mark at the start of the file.
    start: usize,
    /// The offset after the `END` comment and its line ending.
    end: usize,
    /// Whether the block starts with [`BEGIN_AFTER_BREAK`].
    after_break: bool,
    /// The line ending after the `BEGIN` comment, which every line of the block uses.
    eol: &'static [u8],
    /// Whether the `END` comment has a line ending.
    ends_line: bool,
}

/// One line of a file.
struct Line<'a> {
    /// The offset of the line's text, after a byte order mark at the start of the file.
    start: usize,
    /// The offset after the line's line ending.
    next: usize,
    /// The line's text, without the line ending.
    text: &'a [u8],
    /// The line's ending: CRLF, LF, or none for a last line without one.
    eol: &'static [u8],
}

/// The file's lines. Each ends at LF; a CR before the LF belongs to the line ending.
fn lines(file: &[u8]) -> impl Iterator<Item = Line<'_>> {
    let mut start = if file.starts_with(BOM) { BOM.len() } else { 0 };
    std::iter::from_fn(move || {
        if start >= file.len() {
            return None;
        }
        let rest = &file[start..];
        let line = match rest.iter().position(|&byte| byte == b'\n') {
            Some(at) if at > 0 && rest[at - 1] == b'\r' => Line {
                start,
                next: start + at + 1,
                text: &rest[..at - 1],
                eol: b"\r\n",
            },
            Some(at) => Line {
                start,
                next: start + at + 1,
                text: &rest[..at],
                eol: b"\n",
            },
            None => Line {
                start,
                next: file.len(),
                text: rest,
                eol: b"",
            },
        };
        start = line.next;
        Some(line)
    })
}

/// Finds the file's block, or `None` when the file has no `BEGIN` or `END` comment.
fn find(file: &[u8]) -> Result<Option<Block>, Refusal> {
    if file.starts_with(b"\xFF\xFE") || file.starts_with(b"\xFE\xFF") || file.contains(&0) {
        return Err(Refusal::Encoding);
    }
    let mut begins = Vec::new();
    let mut ends = Vec::new();
    for line in lines(file) {
        let text = line.text.trim_ascii_end();
        if text == BEGIN.as_bytes() || text == BEGIN_AFTER_BREAK.as_bytes() {
            begins.push((line.start, text == BEGIN_AFTER_BREAK.as_bytes(), line.eol));
        } else if text == END.as_bytes() {
            ends.push((line.start, line.next, !line.eol.is_empty()));
        }
    }
    match (begins.as_slice(), ends.as_slice()) {
        ([], []) => Ok(None),
        (&[(start, after_break, eol)], &[(end_start, end, ends_line)])
            if start < end_start && !eol.is_empty() =>
        {
            Ok(Some(Block {
                start,
                end,
                after_break,
                eol,
                ends_line,
            }))
        }
        _ if begins.len() > 1 || ends.len() > 1 => Err(Refusal::Duplicated),
        _ => Err(Refusal::Incomplete),
    }
}

/// The line ending a new block uses in `file`.
fn line_ending(file: &[u8]) -> &'static [u8] {
    if file.windows(2).any(|pair| pair == b"\r\n") {
        b"\r\n"
    } else if file.contains(&b'\n') {
        b"\n"
    } else if cfg!(windows) {
        b"\r\n"
    } else {
        b"\n"
    }
}

/// Appends a block that holds `entries` to `out`.
fn render(out: &mut Vec<u8>, after_break: bool, entries: &[Entry], eol: &[u8], ends_line: bool) {
    let begin = if after_break {
        BEGIN_AFTER_BREAK
    } else {
        BEGIN
    };
    for line in [begin, NOTE] {
        out.extend_from_slice(line.as_bytes());
        out.extend_from_slice(eol);
    }
    for entry in entries {
        out.extend_from_slice(entry.address.as_bytes());
        out.push(b' ');
        out.extend_from_slice(entry.name.as_bytes());
        out.extend_from_slice(eol);
    }
    out.extend_from_slice(END.as_bytes());
    if ends_line {
        out.extend_from_slice(eol);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(address: &str, name: &str) -> Entry {
        Entry {
            address: address.to_owned(),
            name: name.to_owned(),
        }
    }

    fn graph() -> Vec<Entry> {
        vec![
            entry("127.0.0.1", "graph.microsoft.com"),
            entry("127.0.0.1", "login.microsoftonline.com"),
        ]
    }

    /// Files as systems ship them and as people leave them.
    const FILES: [&[u8]; 8] = [
        b"",
        b"127.0.0.1 localhost\n",
        b"127.0.0.1 localhost",
        b"127.0.0.1 localhost\r\n::1 localhost\r\n",
        b"\xEF\xBB\xBF# hosts\r\n127.0.0.1 localhost\r\n",
        b"127.0.0.1 localhost\r\n10.0.0.5 build-server",
        b"\n\n",
        b"# only a comment",
    ];

    #[test]
    fn apply_adds_the_block_after_every_existing_byte() {
        let file = b"127.0.0.1 localhost\n10.0.0.5 build-server # by hand\n";
        let applied = apply(file, &graph()).expect("applied");
        assert_eq!(
            String::from_utf8(applied).expect("text"),
            "127.0.0.1 localhost\n10.0.0.5 build-server # by hand\n\
             # BEGIN azure-double hosts\n\
             # Written by azure-double hosts apply. Run azure-double hosts remove to take it out.\n\
             127.0.0.1 graph.microsoft.com\n\
             127.0.0.1 login.microsoftonline.com\n\
             # END azure-double hosts\n"
        );
    }

    #[test]
    fn a_last_line_without_a_line_ending_gets_one_that_remove_takes_back() {
        let file = b"127.0.0.1 localhost\r\n10.0.0.5 build-server";
        let applied = apply(file, &graph()).expect("applied");
        assert_eq!(
            String::from_utf8(applied.clone()).expect("text"),
            "127.0.0.1 localhost\r\n10.0.0.5 build-server\r\n\
             # BEGIN azure-double hosts (a line break was added before this line)\r\n\
             # Written by azure-double hosts apply. Run azure-double hosts remove to take it out.\r\n\
             127.0.0.1 graph.microsoft.com\r\n\
             127.0.0.1 login.microsoftonline.com\r\n\
             # END azure-double hosts\r\n"
        );
        assert_eq!(remove(&applied).expect("removed"), file);
    }

    #[test]
    fn remove_undoes_apply_byte_for_byte() {
        for file in FILES {
            let applied = apply(file, &graph()).expect("applied");
            assert_ne!(applied, file, "{file:?}");
            assert_eq!(entries(&applied).expect("read"), graph(), "{file:?}");
            assert_eq!(remove(&applied).expect("removed"), file, "{file:?}");
            assert_eq!(remove(file).expect("removed"), file, "{file:?}");
        }
    }

    #[test]
    fn apply_twice_gives_the_same_bytes() {
        for file in FILES {
            let once = apply(file, &graph()).expect("applied");
            assert_eq!(apply(&once, &graph()).expect("applied"), once, "{file:?}");
        }
    }

    #[test]
    fn the_block_keeps_its_place_and_the_lines_after_it() {
        let applied = apply(b"# hosts\n127.0.0.1 localhost", &graph()).expect("applied");
        let mut edited = applied.clone();
        edited.extend_from_slice(b"10.0.0.6 added-later\n");

        let fewer = apply(&edited, &graph()[..1]).expect("applied");
        assert_eq!(entries(&fewer).expect("read"), graph()[..1]);
        assert!(fewer.starts_with(b"# hosts\n127.0.0.1 localhost\n# BEGIN azure-double hosts (a"));
        assert!(fewer.ends_with(b"# END azure-double hosts\n10.0.0.6 added-later\n"));
        assert_eq!(
            remove(&fewer).expect("removed"),
            b"# hosts\n127.0.0.1 localhost\n10.0.0.6 added-later\n",
            "the line break it added stays while a line after the block needs it"
        );
        assert_eq!(apply(&fewer, &graph()).expect("applied"), edited);
    }

    #[test]
    fn no_entries_leave_no_block() {
        for file in FILES {
            let applied = apply(file, &graph()).expect("applied");
            assert_eq!(apply(&applied, &[]).expect("applied"), file, "{file:?}");
            assert_eq!(entries(file).expect("read"), [], "{file:?}");
        }
    }

    #[test]
    fn a_broken_block_is_refused() {
        let begin = b"127.0.0.1 localhost\n# BEGIN azure-double hosts\n127.0.0.1 a.test\n";
        let end = b"127.0.0.1 a.test\n# END azure-double hosts\n";
        let reversed = b"# END azure-double hosts\n# BEGIN azure-double hosts\n";
        for file in [&begin[..], end, reversed] {
            assert_eq!(apply(file, &graph()), Err(Refusal::Incomplete), "{file:?}");
            assert_eq!(remove(file), Err(Refusal::Incomplete), "{file:?}");
            assert_eq!(entries(file), Err(Refusal::Incomplete), "{file:?}");
        }
        let once = apply(b"", &graph()).expect("applied");
        let twice = [once.as_slice(), once.as_slice()].concat();
        assert_eq!(apply(&twice, &graph()), Err(Refusal::Duplicated));
        assert_eq!(remove(&twice), Err(Refusal::Duplicated));
    }

    #[test]
    fn utf16_and_nul_bytes_are_refused() {
        for file in [
            &b"\xFF\xFE1\x002\x007\x00"[..],
            b"\xFE\xFF\x001\x002\x007",
            b"127.0.0.1 localhost\n\0",
        ] {
            assert_eq!(apply(file, &graph()), Err(Refusal::Encoding), "{file:?}");
            assert_eq!(remove(file), Err(Refusal::Encoding), "{file:?}");
        }
    }

    #[test]
    fn other_addresses_for_the_same_names_are_conflicts() {
        let file = b"\xEF\xBB\xBF10.0.0.5 Graph.Microsoft.com\n\
            127.0.0.1 login.microsoftonline.com\n\
            # 10.0.0.7 graph.microsoft.com\n\
            10.0.0.8 other.test # graph.microsoft.com\n";
        let applied = apply(file, &graph()).expect("applied");
        let expected = [Conflict {
            line: 1,
            address: "10.0.0.5".to_owned(),
            name: "Graph.Microsoft.com".to_owned(),
        }];
        assert_eq!(conflicts(file, &graph()), expected);
        assert_eq!(
            conflicts(&applied, &graph()),
            expected,
            "the block's own lines aren't conflicts"
        );
    }
}
