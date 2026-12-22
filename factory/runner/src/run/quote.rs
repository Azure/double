//! Bounded quotes of a failed program's output, for a repair task or a run's error. A quote keeps
//! what says why the program failed: the findings a check reports when it reports any, and
//! otherwise the end of the output, where a program prints its verdict after any setup. A line
//! before a quote says what it left out.

/// The most bytes of one output stream a quote keeps, besides the lines that say what it left out.
pub(crate) const DETAIL: usize = 4096;

/// The end of `text`, the output stream named `name`: at most `DETAIL` bytes, cut between
/// characters. When it is cut, a line before it says how many bytes of the start were left out.
/// `None` when `text` holds only white space.
pub(crate) fn ending(name: &str, text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let start = (text.len().saturating_sub(DETAIL)..=text.len())
        .find(|&start| text.is_char_boundary(start))
        .unwrap_or(text.len());
    if start == 0 {
        return Some(text.to_owned());
    }
    Some(format!(
        "[{start} earlier bytes of {name} omitted]\n{}",
        &text[start..]
    ))
}

/// What a failed check of step `step` printed on the output stream `name`, `text`. When `text`
/// has finding lines about the step, the quote is those lines alone, in order: the last whole
/// ones that fit in `DETAIL` bytes, after a line that says how many bytes of other output were
/// left out and, when some findings don't fit, a line that says how many earlier ones were left
/// out. Otherwise, and when even the last finding is longer than `DETAIL` bytes, it is the
/// `ending` of `text`.
pub(crate) fn findings(step: &str, name: &str, text: &str) -> Option<String> {
    let mut found = Vec::new();
    let mut other = 0;
    for piece in text.split_inclusive('\n') {
        let line = piece.trim_end_matches(['\r', '\n']);
        if finding(step, line) {
            found.push(line);
        } else if !line.trim().is_empty() {
            other += piece.len();
        }
    }
    let mut kept = 0;
    let mut size = 0;
    for line in found.iter().rev() {
        let added = line.len() + usize::from(kept > 0);
        if size + added > DETAIL {
            break;
        }
        size += added;
        kept += 1;
    }
    if kept == 0 {
        return ending(name, text);
    }
    let mut quote = Vec::new();
    if other > 0 {
        quote.push(format!("[{other} other bytes of {name} omitted]"));
    }
    match found.len() - kept {
        0 => {}
        1 => quote.push("[1 earlier finding line omitted]".to_owned()),
        left => quote.push(format!("[{left} earlier finding lines omitted]")),
    }
    quote.extend(
        found[found.len() - kept..]
            .iter()
            .map(|line| (*line).to_owned()),
    );
    Some(quote.join("\n"))
}

/// Whether `line` reports a finding about step `step` in the form the prompts check prints each
/// defect it finds, `{step}: {code}: {detail}` (`report` in `factory/checks/prompts/src/main.rs`),
/// where `code` is lowercase letters, digits, and hyphens, and `detail` isn't empty.
fn finding(step: &str, line: &str) -> bool {
    line.strip_prefix(step)
        .and_then(|rest| rest.strip_prefix(": "))
        .and_then(|rest| rest.split_once(": "))
        .is_some_and(|(code, detail)| {
            !code.is_empty()
                && code
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
                && !detail.trim().is_empty()
        })
}
