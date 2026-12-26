//! Splits a page at the two comments that mark a generated block.

/// Returns the parts of `text` around the block that the comments `start` and `end` mark.
///
/// The parts are the text through the first `start`, the block between the two, and the text
/// from the next `end`. Returns `None` when the text lacks `start` or has no `end` after it.
/// The comments are found as written, in a code block too.
#[must_use]
pub fn between<'t>(text: &'t str, start: &str, end: &str) -> Option<[&'t str; 3]> {
    let (before, rest) = text.split_at(text.find(start)? + start.len());
    let (block, after) = rest.split_at(rest.find(end)?);
    Some([before, block, after])
}

#[cfg(test)]
mod tests {
    use super::between;

    const START: &str = "<!-- a:start -->";
    const END: &str = "<!-- a:end -->";

    #[test]
    fn a_page_splits_at_its_first_start_and_the_next_end() {
        let page = "Before.\n<!-- a:start -->\nold\n<!-- a:end -->\nAfter.\n<!-- a:end -->\n";
        assert_eq!(
            between(page, START, END),
            Some([
                "Before.\n<!-- a:start -->",
                "\nold\n",
                "<!-- a:end -->\nAfter.\n<!-- a:end -->\n"
            ])
        );
        assert_eq!(
            between("<!-- a:start --><!-- a:end -->", START, END),
            Some([START, "", END])
        );
    }

    #[test]
    fn a_page_without_both_comments_in_order_has_no_block() {
        for page in [
            "# Page\n",
            "<!-- a:start -->\nrow\n",
            "row\n<!-- a:end -->\n",
            "<!-- a:end -->\nrow\n<!-- a:start -->\n",
        ] {
            assert_eq!(between(page, START, END), None, "{page}");
        }
    }
}
