//! Matches what a command printed with the output that a page shows for it. A `...` line in the
//! shown output stands for any number of lines, and `[..]` within a line stands for any text, such
//! as a time that differs on every run. Every other line and character must match exactly.
//!
//! `cargo xtask guide-check` matches a guide's `console output` blocks with it, and the factory's
//! `prompts` check matches a service page's demonstrations with the output the accepted build
//! printed when the factory replayed them.

/// In a line of shown output, stands for any text, such as a time that differs on every run.
const ANY_TEXT: &str = "[..]";

/// Whether `printed` matches the lines the guide shows, where a `...` line stands for any number
/// of lines and `[..]` within a line for any text.
pub(crate) fn matches(shown: &[String], printed: &str) -> bool {
    let printed: Vec<&str> = printed.lines().collect();
    let mut parts = shown.split(|line| line == "...");
    let first = parts.next().unwrap_or_default();
    let rest: Vec<&[String]> = parts.collect();
    let Some((last, middle)) = rest.split_last() else {
        return same(first, &printed);
    };
    let Some(end) = printed.len().checked_sub(last.len()) else {
        return false;
    };
    if end < first.len() || !same(first, &printed[..first.len()]) || !same(last, &printed[end..]) {
        return false;
    }
    let mut at = first.len();
    for part in middle {
        let found = (at..=end).find(|&start| {
            start + part.len() <= end && same(part, &printed[start..start + part.len()])
        });
        match found {
            Some(start) => at = start + part.len(),
            None => return false,
        }
    }
    true
}

fn same(shown: &[String], printed: &[&str]) -> bool {
    shown.len() == printed.len()
        && shown
            .iter()
            .zip(printed)
            .all(|(left, right)| same_line(left, right))
}

/// Whether one printed line matches one shown line, where `[..]` stands for any text, even none.
fn same_line(shown: &str, printed: &str) -> bool {
    let mut pieces = shown.split(ANY_TEXT);
    let first = pieces.next().unwrap_or_default();
    let rest: Vec<&str> = pieces.collect();
    let Some((last, middle)) = rest.split_last() else {
        return shown == printed;
    };
    if printed.len() < first.len() + last.len()
        || !printed.starts_with(first)
        || !printed.ends_with(last)
    {
        return false;
    }
    let mut left = &printed[first.len()..printed.len() - last.len()];
    for piece in middle {
        match left.find(piece) {
            Some(at) => left = &left[at + piece.len()..],
            None => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::matches;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn output_matches_line_for_line_and_dots_stand_for_any_lines() {
        let printed = "one\ntwo\nthree\nfour\n";
        for (shown, expected) in [
            ("one\ntwo\nthree\nfour", true),
            ("one\ntwo\nthree", false),
            ("one\ntwo\nthree\nfour\nfive", false),
            ("one\nTwo\nthree\nfour", false),
            ("...", true),
            ("...\nfour", true),
            ("one\n...", true),
            ("one\n...\nfour", true),
            ("one\n...\nthree\n...\nfour", true),
            ("one\n...\nthree\nfour\n...", true),
            ("...\ntwo\n...", true),
            ("...\nthree\ntwo\n...", false),
            ("one\n...\none", false),
            ("one\n...\nfive", false),
        ] {
            assert_eq!(
                matches(&lines(shown), printed),
                expected,
                "{shown:?} against {printed:?}"
            );
        }
        assert!(matches(&[], ""));
        assert!(!matches(&[], "unexpected\n"));
        assert!(!matches(&lines("expected"), ""));
    }

    #[test]
    fn bracketed_dots_stand_for_any_text_within_one_line() {
        let printed = "2026-12-12T07:54:27.898Z  graph  GET  404  0  unrouted\nnext\n";
        for (shown, expected) in [
            ("[..]  graph  GET  404  [..]  unrouted\nnext", true),
            ("[..]\n[..]", true),
            ("2026-[..]Z  graph[..]\nnext", true),
            (
                "[..]2026-12-12T07:54:27.898Z  graph  GET  404  0  unrouted[..]\nnext",
                true,
            ),
            ("[..]  GET[..]404[..]\n...", true),
            ("...\n[..]ext", true),
            ("[..]  graph  GET  404  [..]  routed\nnext", false),
            ("[..]  keyVault[..]\nnext", false),
            ("[..]unrouted[..]graph[..]\nnext", false),
            ("[..]\n[..]\n[..]", false),
            ("[..]", false),
        ] {
            assert_eq!(
                matches(&lines(shown), printed),
                expected,
                "{shown:?} against {printed:?}"
            );
        }
        assert!(!matches(&lines("ab[..]ba"), "aba\n"));
        assert!(matches(&lines("ab[..]ba"), "abba\n"));
        assert!(!matches(&lines("[..]"), ""));
    }
}
