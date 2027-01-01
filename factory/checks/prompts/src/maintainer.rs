//! Whether a contribution review needs a maintainer. The `prompts` check and `pr-watch` both
//! include this file, so the result and the label follow from the same line of the report. The
//! watcher also sets the label for a change to workflows or agent rules.

/// The first step contract that holds a review's result to its maintainer line. A report from an
/// older contract can need a maintainer without saying so.
pub(crate) const FROM: u8 = 44;

/// How the report's maintainer line starts, as the contribution review skill gives it.
const LINE: &str = "⚠️ **A maintainer needs to review this PR.**";

/// Whether `report` has the maintainer line, which comes before its first table. The same text
/// after that, such as in a finding that quotes the line, doesn't count.
pub(crate) fn needed(report: &str) -> bool {
    report
        .lines()
        .take_while(|line| !line.starts_with('|'))
        .any(|line| line.starts_with(LINE))
}
