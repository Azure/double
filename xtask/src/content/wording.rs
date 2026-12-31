//! Wording rules for the documentation that the documentation instructions
//! cover, which [`markdown::wording`] applies line by line.
//!
//! The rules skip fenced code blocks and quoted lines that start with `>`.

use std::path::Path;

use azure_double_markdown as markdown;

use super::Finding;

/// Whether the rules apply to the file: Markdown under `docs/`, any
/// `README.md`, `CONTRIBUTING.md`, and `AGENTS.md`, except fixtures, which hold
/// test data.
pub(super) fn applies(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let markdown = Path::new(name)
        .extension()
        .is_some_and(|extension| extension == "md");
    let covered = (path.starts_with("docs/") && markdown)
        || name == "README.md"
        || path == "CONTRIBUTING.md"
        || path == "AGENTS.md";
    covered && !path.split('/').any(|part| part == "fixtures")
}

/// Checks each prose line of a Markdown file.
pub(super) fn check(path: &str, text: &str) -> Vec<Finding> {
    markdown::lines(text)
        .into_iter()
        .filter(|(_, line)| !line.starts_with('>'))
        .flat_map(|(number, line)| {
            markdown::wording::check(line)
                .into_iter()
                .map(move |message| Finding::error(path, number, message))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<usize> {
        check("docs/page.md", text)
            .iter()
            .map(|finding| finding.line)
            .collect()
    }

    #[test]
    fn temporal_words_are_found_as_whole_words_in_any_case() {
        let text = "The task doesn't support it yet.\nCurrently, the task runs.\nKeep it for now.\nToday the portal shows it.\nThe yeti eats.\nThe currentlyish rule.\n";

        assert_eq!(lines(text), [1, 2, 3, 4]);
        assert_eq!(
            check("docs/page.md", "Not yet.")[0].to_string(),
            "error: docs/page.md:1: \"yet\" dates the statement. Describe the product as it is, in present tense, and leave out the time."
        );
    }

    #[test]
    fn there_openers_are_found_only_at_the_start_of_a_sentence() {
        let text = "There is a task.\nIt runs. There's a step.\n- There are two.\n| There is a cell |\nIf There is text.\nThe step is there.\nThese are steps.\n";

        assert_eq!(lines(text), [1, 2, 3, 4]);
    }

    #[test]
    fn inline_code_closes_on_a_run_of_the_same_length() {
        assert_eq!(
            lines("The message is `` `x` doesn't run yet ``.\n"),
            Vec::<usize>::new()
        );
        assert_eq!(lines("A lone ` backtick, yet.\n"), [1]);
        assert_eq!(lines("Run ``a`` and `b`, for now.\n"), [1]);
    }

    #[test]
    fn code_quotes_and_fences_are_skipped() {
        let text = "Run `git log --since=yesterday` and `echo yet`.\n> There is a quote with yet.\n```console\n$ echo yet\nThere is output.\n```\n~~~\n```\nyet\n~~~\nThe rule reads this line for now.\n";

        assert_eq!(lines(text), [11]);
    }

    #[test]
    fn a_fence_can_open_on_a_list_item_line() {
        let text = "- ```bash\n  echo yet\n  ```\n\nThe step runs for now.\n";

        assert_eq!(lines(text), [5]);
        assert_eq!(
            lines("1. Run it:\n   1) ~~~\n      There is code.\n      ~~~\n   There is a task.\n"),
            [5]
        );
        // A list that doesn't start at 1 can't interrupt a paragraph, so `2) ~~~` continues it.
        assert_eq!(
            lines("1. Run it:\n   2) ~~~\n      There is code.\n      ~~~\n   There is a task.\n"),
            [3]
        );
    }

    #[test]
    fn an_opener_after_an_ordered_list_marker_is_found() {
        assert_eq!(lines("1) There is a task.\n"), [1]);
        assert_eq!(lines("12. There are tasks.\n"), [1]);
        assert_eq!(
            lines("1) If there is a task, run it.\n"),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn a_triple_backtick_span_at_the_start_of_a_line_opens_no_fence() {
        let text =
            "```yet``` is a span, and the rule reads yet after it.\nThere is a line after it.\n";
        assert_eq!(lines(text), [1, 2]);
    }

    #[test]
    fn an_escaped_backtick_opens_no_code_span() {
        assert_eq!(lines("Type \\` today, then type \\` again.\n"), [1]);
    }

    #[test]
    fn an_opener_in_emphasis_is_found() {
        assert_eq!(lines("**There is** a task.\n_There are_ two.\n"), [1, 2]);
    }

    #[test]
    fn a_fence_closes_only_on_its_own_marker() {
        let text = "````markdown\n```bash\necho yet\n```\nThere is code.\n````\nThe rule reads this line for now.\n";

        assert_eq!(lines(text), [7]);
        assert_eq!(lines("```\ncode\n```bash\nyet\n```\nfor now\n"), [6]);
    }

    #[test]
    fn curly_quotes_are_found() {
        assert_eq!(
            lines("The \u{201C}portal\u{201D} opens.\nIt\u{2019}s open.\n"),
            [1, 2]
        );
        assert_eq!(
            lines("The \"portal\" opens.\nIt's open.\n"),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn avoided_words_are_found_as_whole_words_in_any_case() {
        let text = "The registry is the source of truth.\nHonestly, it runs.\nThe check earns its place.\nThe task folds the two lists.\nThe folder holds a truthy value and learns it tenfold.\nRun `fold` on the list.\nThe trust store has the shape of a folder.\n";

        assert_eq!(lines(text), [1, 2, 3, 4]);
        assert_eq!(
            check("docs/page.md", "It Earned it.")[0].to_string(),
            "error: docs/page.md:1: \"earned\" is a word that the documentation instructions avoid. Say what happens in plain words."
        );
    }

    #[test]
    fn the_word_rules_skip_targets_urls_paths_and_joined_words() {
        let text = "Read [the module](../src/fold.rs) and [the page](truth.md \"Title\").\nSee https://example.com/fold/today and docs/yet/fold.md.\n[module]: fold.md\nIt grows two-fold with fold_left in fold.rs and a re-fold.\nRead [the truth](page.md) here.\nThe _fold_ and the fold. Then the fold-\n";

        assert_eq!(lines(text), [5, 6]);
    }

    #[test]
    fn an_em_dash_beside_an_unpaired_quote_is_skipped() {
        let text = "A 5\" screen \u{2014} wide.\nFirst \u{2014} then a 5\" screen.\nIt prints \"a\" and \"b \u{2014} c.\n";

        assert_eq!(lines(text), [2]);
    }

    #[test]
    fn an_em_dash_is_found_outside_a_quotation() {
        let text = "The task runs \u{2014} then stops.\nThe page says \"run it \u{2014} then stop\" in its title.\nIt prints \"done\" \u{2014} then stops.\nRun `a \u{2014} b` here.\n> A quoted line \u{2014} as written.\nA hyphen - and an en dash \u{2013} pass.\n";

        assert_eq!(lines(text), [1, 3]);
        assert_eq!(
            check("docs/page.md", "One \u{2014} two.")[0].to_string(),
            "error: docs/page.md:1: The line has an em dash outside a quotation. Use a comma, a colon, or a new sentence instead."
        );
    }

    /// Each word that the rules read from the documentation instructions,
    /// which the list here follows.
    #[test]
    fn the_avoided_words_match_the_documentation_instructions() {
        let instructions =
            include_str!("../../../.github/instructions/documentation.instructions.md");

        assert!(
            instructions.contains(
                "Avoid *truth*, *trust*, and *honest* as claims about the product, the verbs *earn* and *shape*, and the word *fold*."
            ),
            "Update AVOIDED and its tests to the words the instructions avoid."
        );
        assert!(
            instructions.contains("Don't use an em dash outside a quotation."),
            "Update the em dash rule to the instructions' writing rules."
        );
    }

    /// The `applyTo` globs of the documentation instructions, which `applies`
    /// follows.
    const APPLY_TO: &str = "docs/**/*.md,README.md,**/README.md,CONTRIBUTING.md,AGENTS.md";

    #[test]
    fn the_covered_pages_match_the_documentation_instructions() {
        let instructions =
            include_str!("../../../.github/instructions/documentation.instructions.md");

        assert!(
            instructions
                .lines()
                .any(|line| line == format!("applyTo: \"{APPLY_TO}\"")),
            "Update `applies`, its tests, and APPLY_TO to the instructions' applyTo line."
        );
    }

    #[test]
    fn the_rules_cover_the_documentation_pages() {
        for path in [
            "docs/page.md",
            "docs/services/graph/README.md",
            "README.md",
            "portal/README.md",
            "CONTRIBUTING.md",
            "AGENTS.md",
        ] {
            assert!(applies(path), "{path}");
        }
        for path in [
            "docs/services/services.yaml",
            "SECURITY.md",
            "factory/fixtures/prompts/docs/README.md",
            "xtask/notes.md",
        ] {
            assert!(!applies(path), "{path}");
        }
    }
}
