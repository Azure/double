//! Bounded quotes of a failed program's output, for a repair task or a run's error. A quote keeps
//! what says why the program failed: the findings a check reports when it reports any, and
//! otherwise the end of the output, where a program prints its verdict after any setup. A line
//! before a quote says what it left out.

/// The most bytes of one output stream a quote keeps, besides the lines that say how much other
/// output and how many finding lines it left out.
pub(crate) const DETAIL: usize = 4096;

/// The end of `text`, the output stream named `name`: at most `DETAIL` bytes, cut between
/// characters. When it is cut, a line before it says how many bytes of the start were left out.
/// `None` when `text` holds only white space.
pub(crate) fn ending(name: &str, text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let tail = tail(text, DETAIL);
    let start = text.len() - tail.len();
    if start == 0 {
        return Some(tail.to_owned());
    }
    Some(format!("[{start} earlier bytes of {name} omitted]\n{tail}"))
}

/// The last `most` bytes of `text`, or fewer so that it starts between characters.
fn tail(text: &str, most: usize) -> &str {
    let start = (text.len().saturating_sub(most)..=text.len())
        .find(|&start| text.is_char_boundary(start))
        .unwrap_or(text.len());
    &text[start..]
}

/// What a failed check of step `step` printed on the output stream `name`, `text`. When `text`
/// has finding lines about the step, the quote is those findings alone, in order: the last whole
/// finding lines that fit in `DETAIL` bytes, after a line that says how many bytes of other
/// output were left out and, when some findings don't fit, a line that says how many earlier
/// ones were left out. The indented lines right after a finding line are its detail. The bytes
/// the finding lines leave of `DETAIL` are shared among the details, and each keeps its end.
/// When that cuts any detail, one line says how many bytes of details were left out, and counts
/// toward `DETAIL`.
/// Otherwise, and when even the last finding is longer than `DETAIL` bytes, it is the
/// `ending` of `text`.
pub(crate) fn findings(step: &str, name: &str, text: &str) -> Option<String> {
    let mut found: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut other = 0;
    let mut detailing = false;
    for piece in text.split_inclusive('\n') {
        let line = piece.trim_end_matches(['\r', '\n']);
        match found.last_mut() {
            Some((_, detail)) if detailing && line.starts_with("  ") => detail.push(line),
            _ => {
                detailing = finding(step, line);
                if detailing {
                    found.push((line, Vec::new()));
                } else if !line.trim().is_empty() {
                    other += piece.len();
                }
            }
        }
    }
    let (lines, details): (Vec<&str>, Vec<String>) = found
        .into_iter()
        .map(|(line, detail)| (line, detail.join("\n")))
        .unzip();
    let detailed: usize = details.iter().map(String::len).sum();
    let whole: usize = lines.iter().map(|line| line.len() + 1).sum::<usize>()
        + details
            .iter()
            .filter(|detail| !detail.is_empty())
            .map(|detail| detail.len() + 1)
            .sum::<usize>();
    // When the details must be cut, the limit also holds the line that says so.
    let limit = if detailed > 0 && whole > DETAIL + 1 {
        DETAIL - cut_details(detailed).len() - 1
    } else {
        DETAIL
    };
    let mut kept = 0;
    let mut size = 0;
    for line in lines.iter().rev() {
        let added = line.len() + usize::from(kept > 0);
        if size + added > limit {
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
    let first = lines.len() - kept;
    let ends = shares(&details[first..], limit - size);
    let cut = detailed - ends.iter().map(|end| end.len()).sum::<usize>();
    match first {
        0 => {}
        1 => quote.push("[1 earlier finding line omitted]".to_owned()),
        left => quote.push(format!("[{left} earlier finding lines omitted]")),
    }
    if cut > 0 {
        quote.push(cut_details(cut));
    }
    for (line, end) in lines[first..].iter().zip(ends) {
        quote.push((*line).to_owned());
        if !end.is_empty() {
            quote.push(end.to_owned());
        }
    }
    Some(quote.join("\n"))
}

/// The end of each detail that the quote keeps, empty when none of it is kept. Together they
/// take at most `left` bytes, with the line break before each. The shortest is taken first, so
/// what it doesn't use of an equal share goes to the longer ones.
fn shares(details: &[String], mut left: usize) -> Vec<&str> {
    let mut order: Vec<usize> = (0..details.len())
        .filter(|&index| !details[index].is_empty())
        .collect();
    order.sort_by_key(|&index| details[index].len());
    let mut kept = vec![""; details.len()];
    for (done, &index) in order.iter().enumerate() {
        let share = left / (order.len() - done);
        kept[index] = tail(&details[index], share.saturating_sub(1));
        if !kept[index].is_empty() {
            left -= kept[index].len() + 1;
        }
    }
    kept
}

/// The line that says how many bytes the quote cut from the findings' details.
fn cut_details(bytes: usize) -> String {
    format!("[{bytes} earlier bytes of finding details omitted]")
}

/// Whether `line` reports a finding about step `step` in the form the prompts check prints each
/// defect it finds, `{step}: {code}: {detail}` (`report` in `factory/checks/prompts/src/main.rs`),
/// where `code` is lowercase letters, digits, and hyphens, and `detail` isn't empty. The check
/// indents each later line of a detail by two spaces.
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
