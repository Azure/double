//! The test link rule: each link in the **Tests** column of a service root page's
//! `## Emulated scenarios` table names a test by its name and its file's extension in code, such as
//! `` `test_peek.py` ``, and links the line of the test's source file that defines it, as
//! `run.py#L42`. `cargo xtask test-links` rewrites each line number that no longer points at the
//! definition, when the file defines the test on exactly one line.
//!
//! A line defines a test when it declares it: `def` and the name in Python, `fn` and the name in
//! Rust, `function` and the name in JavaScript or TypeScript or a shell script, a return type, the
//! name, and `(` in .NET or Java, or the name and `()` at the start of a shell script's line. A call
//! of the test or a comment, even one that ends a line of code, defines nothing. A JavaScript or TypeScript test may be named by its
//! title, as `` `tags a build.js` ``, which a line such as `test("tags a build", ...)` or
//! `it('tags a build', ...)` defines.
//!
//! Each cell lists its tests in the language order of
//! [`LANGUAGES`](super::service_pages::LANGUAGES), by the extension of each test's file.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

use super::service_pages::{SCENARIOS, out_of_order, registered, section, table_in};
use super::{Finding, links};
use crate::operations::page_path;
use crate::workspace_root;

const USAGE: &str = "Usage: cargo xtask test-links [<workspace root>]";

/// The command that rewrites stale line numbers.
const COMMAND: &str = "cargo xtask test-links";

/// The service registry, relative to the workspace root.
const REGISTRY: &str = "docs/services/services.yaml";

/// The column of the scenarios table that links the tests.
const TESTS: &str = "Tests";

/// The extensions of the test files that a link may name.
const EXTENSIONS: [&str; 8] = ["cs", "py", "js", "mjs", "ts", "rs", "sh", "java"];

/// The extensions whose tests may be named by a string literal.
const TITLED: [&str; 3] = ["js", "mjs", "ts"];

/// One link of the Tests column.
struct Link {
    /// The line of the table row, counted from 1.
    line: usize,
    /// The link's target as written.
    target: String,
    /// Where the target is in the page's text, in bytes.
    span: Range<usize>,
    /// The test's name, the link text without its extension, or the problem with the link.
    test: Result<Test, String>,
}

/// What a well-formed link names.
struct Test {
    name: String,
    extension: String,
    /// The linked file, from the repository root.
    file: String,
    /// The linked line, counted from 1.
    number: usize,
}

/// What a link's line needs.
enum Verdict {
    Current,
    /// The file defines the test on this other line only.
    Moved(usize),
    Problem(String),
}

/// The file that each well-formed link of the root page `text` at `page` names, from the
/// repository root, so the caller can read them for [`check`].
pub(super) fn targets(page: &str, text: &str) -> Vec<String> {
    read_links(page, text)
        .into_iter()
        .filter_map(|link| link.test.ok().map(|test| test.file))
        .collect()
}

/// Checks the test links of the root page `text` at `page`. `sources` maps each tracked file that
/// [`targets`] names to its text.
pub(super) fn check(page: &str, text: &str, sources: &BTreeMap<String, String>) -> Vec<Finding> {
    let links = read_links(page, text);
    let mut findings: Vec<Finding> = links
        .iter()
        .filter_map(|link| {
            let message = match verdict(link, |file| sources.get(file).cloned()) {
                Verdict::Current => return None,
                Verdict::Moved(number) => format!(
                    "The link {} names a line that doesn't define the test, which line {number} does. Run `{COMMAND}` to update it.",
                    link.target
                ),
                Verdict::Problem(message) => message,
            };
            Some(Finding::error(page, link.line, message))
        })
        .collect();
    let mut rows: BTreeMap<usize, Vec<(usize, String, &str)>> = BTreeMap::new();
    for link in &links {
        if let Ok(test) = &link.test {
            rows.entry(link.line).or_default().push((
                link.line,
                format!("`{}.{}`", test.name, test.extension),
                language(&test.extension),
            ));
        }
    }
    for tests in rows.into_values() {
        findings.extend(out_of_order(page, tests, "tests of the cell"));
    }
    findings
}

/// The language whose tests a file with the extension `extension` holds, as
/// [`LANGUAGES`](super::service_pages::LANGUAGES) names it.
fn language(extension: &str) -> &'static str {
    match extension {
        "cs" => ".NET",
        "py" => "Python",
        "js" | "mjs" | "ts" => "JavaScript",
        "java" => "Java",
        "rs" => "Rust",
        _ => "Shell",
    }
}

/// Rewrites each stale line number in the test links of every registered service's root page
/// under the workspace root, and prints each link that it can't fix. A registered service without
/// a root page has no links.
///
/// # Errors
///
/// Returns an error when an argument other than one workspace root is given, the registry or an
/// existing page can't be read or written, a short name isn't one folder name, a page is or goes
/// through a link, or a link can't be fixed.
pub(crate) fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut args = args.into_iter();
    let root = match (args.next(), args.next()) {
        (None, _) => workspace_root().to_path_buf(),
        (Some(root), None) if !root.to_string_lossy().starts_with('-') => PathBuf::from(root),
        _ => return Err(USAGE.into()),
    };
    let registry = fs::read_to_string(root.join(REGISTRY))
        .map_err(|error| format!("could not read {REGISTRY}: {error}"))?;
    let services = registered(&registry).map_err(|error| format!("{REGISTRY} {error}"))?;
    let mut out = io::stdout();
    let mut problems = Vec::new();
    for (short, _) in services {
        let page = page_path(&root, &short, "README.md")?;
        let text = match fs::read_to_string(root.join(&page)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("could not read {page}: {error}").into()),
        };
        let (fixed, unfixed) = fix(&root, &page, &text);
        problems.extend(unfixed);
        if fixed != text {
            fs::write(root.join(&page), fixed)
                .map_err(|error| format!("could not write {page}: {error}"))?;
            writeln!(out, "Wrote {page}.")?;
        }
    }
    if problems.is_empty() {
        writeln!(out, "Each test link names the line that defines its test.")?;
        return Ok(());
    }
    Err(problems
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
        .into())
}

/// The root page `text` at `page` with each moved test's line number updated, and a finding for
/// each link that can't be fixed. Each link's target is rewritten where the Tests cell holds it,
/// so a link in another cell, or another link with the same stale target, stays as it is.
fn fix(root: &Path, page: &str, text: &str) -> (String, Vec<Finding>) {
    let mut fixed = text.to_owned();
    let mut problems = Vec::new();
    let mut updates = Vec::new();
    for link in read_links(page, text) {
        match verdict(&link, |file| fs::read_to_string(root.join(file)).ok()) {
            Verdict::Current => {}
            Verdict::Moved(number) => {
                let (file, _) = link.target.split_once('#').unwrap_or((&link.target, ""));
                updates.push((link.span, format!("{file}#L{number}")));
            }
            Verdict::Problem(message) => problems.push(Finding::error(page, link.line, message)),
        }
    }
    // From the end, so each earlier span is still where it was.
    for (span, updated) in updates.into_iter().rev() {
        fixed.replace_range(span, &updated);
    }
    (fixed, problems)
}

/// What `link` needs, with `source` giving the text of a file from the repository root, or
/// `None` when the file isn't there.
fn verdict(link: &Link, source: impl FnOnce(&str) -> Option<String>) -> Verdict {
    let test = match &link.test {
        Ok(test) => test,
        Err(problem) => return Verdict::Problem(problem.clone()),
    };
    let Some(contents) = source(&test.file) else {
        return Verdict::Problem(format!(
            "The link {} names {}, which Git doesn't track. Link the test's source file.",
            link.target, test.file
        ));
    };
    let lines: Vec<&str> = contents.lines().collect();
    if lines
        .get(test.number - 1)
        .is_some_and(|line| defines(line, &test.name, &test.extension))
    {
        return Verdict::Current;
    }
    let found: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| defines(line, &test.name, &test.extension))
        .map(|(index, _)| index + 1)
        .collect();
    match found.as_slice() {
        [number] => Verdict::Moved(*number),
        [] => Verdict::Problem(format!(
            "{} doesn't define `{}`. Link the test that runs the scenario, by its name.",
            test.file, test.name
        )),
        several => Verdict::Problem(format!(
            "Line {} of {} doesn't define `{}`, and lines {} each could. Link the line of the test that runs the scenario.",
            test.number,
            test.file,
            test.name,
            several
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Whether `line` of a file with the extension `extension` defines the test `name`: a Python
/// `def`, a Rust `fn`, a JavaScript `function` or `test` or `it` call with the title, a .NET or
/// Java method declaration, or a shell function. A call of the test and a comment define nothing.
fn defines(line: &str, name: &str, extension: &str) -> bool {
    if line.trim_start().starts_with('*') {
        return false;
    }
    let code = code(line, extension);
    let code = code.trim_start();
    match extension {
        "py" => keyword_before(code, "def", name),
        "rs" => keyword_before(code, "fn", name),
        "cs" | "java" => method(code, name),
        "sh" => {
            keyword_before(code, "function", name)
                || code
                    .strip_prefix(name)
                    .map(str::trim_start)
                    .and_then(|rest| rest.strip_prefix('('))
                    .is_some_and(|rest| rest.trim_start().starts_with(')'))
        }
        extension if TITLED.contains(&extension) => {
            keyword_before(code, "function", name) || titled(code, name)
        }
        _ => false,
    }
}

/// The code of `line` in a file with the extension `extension`, without its comments: a `#`
/// comment in Python or a shell script, and a `//` or `/* */` comment in the other languages. A
/// comment marker inside a string literal is code, so a quoted title keeps it.
fn code(line: &str, extension: &str) -> String {
    let hash = matches!(extension, "py" | "sh");
    let quotes: &[char] = match extension {
        "js" | "mjs" | "ts" => &['"', '\'', '`'],
        // A Rust `'` starts a lifetime as often as a character, which `character_literal` reads.
        "rs" => &['"'],
        _ => &['"', '\''],
    };
    let mut code = String::with_capacity(line.len());
    let mut quote = None;
    let mut rest = line;
    while let Some(character) = rest.chars().next() {
        let width = character.len_utf8();
        if let Some(open) = quote {
            let escaped = character == '\\' && !(extension == "sh" && open == '\'');
            let taken = if escaped {
                rest.chars()
                    .nth(1)
                    .map_or(width, |next| width + next.len_utf8())
            } else {
                width
            };
            if character == open {
                quote = None;
            }
            code.push_str(&rest[..taken]);
            rest = &rest[taken..];
            continue;
        }
        if hash {
            // A shell `#` starts a comment only as the start of a word, not as in `$#`.
            if character == '#'
                && (extension == "py" || code.chars().next_back().is_none_or(char::is_whitespace))
            {
                break;
            }
        } else if rest.starts_with("//") {
            break;
        } else if let Some(comment) = rest.strip_prefix("/*") {
            let Some(end) = comment.find("*/") else {
                break;
            };
            code.push(' ');
            rest = &comment[end + 2..];
            continue;
        }
        if extension == "rs" && character == '\'' {
            if let Some(literal) = character_literal(rest) {
                code.push_str(&rest[..literal]);
                rest = &rest[literal..];
                continue;
            }
        } else if quotes.contains(&character) {
            quote = Some(character);
        }
        code.push(character);
        rest = &rest[width..];
    }
    code
}

/// The length of the Rust character literal that `rest` starts with, such as `'"'` or `'\''`, or
/// `None` when its `'` starts a lifetime.
fn character_literal(rest: &str) -> Option<usize> {
    let inner = rest.strip_prefix('\'')?;
    let length = if let Some(escape) = inner.strip_prefix('\\') {
        1 + escape.find('\'')?.max(1)
    } else {
        inner.chars().next()?.len_utf8()
    };
    inner[length..].starts_with('\'').then_some(length + 2)
}

/// Whether `character` can be part of an identifier.
fn word(character: Option<char>) -> bool {
    character.is_some_and(|character| character.is_alphanumeric() || character == '_')
}

/// Whether `code` has the word `keyword`, whitespace, and the word `name`.
fn keyword_before(code: &str, keyword: &str, name: &str) -> bool {
    code.match_indices(keyword).any(|(at, _)| {
        let rest = &code[at + keyword.len()..];
        let name_at = rest.trim_start();
        !word(code[..at].chars().next_back())
            && name_at.len() < rest.len()
            && name_at
                .strip_prefix(name)
                .is_some_and(|after| !word(after.chars().next()))
    })
}

/// Whether `code` declares the .NET or Java method `name`: the name and `(` follow a return type,
/// such as `Task<int>`, `byte[]`, or `int?`, not an operator such as `=>`, `->`, or `?`, a member
/// access, or a keyword that starts a call.
fn method(code: &str, name: &str) -> bool {
    const CALLS: [&str; 8] = [
        "return", "await", "new", "throw", "yield", "else", "case", "in",
    ];
    code.match_indices(name).any(|(at, _)| {
        let before = code[..at].trim_end();
        let previous = before
            .rsplit(|character: char| character.is_whitespace())
            .next()
            .unwrap_or_default();
        before.len() < at
            && !word(code[..at].chars().next_back())
            && code[at + name.len()..].trim_start().starts_with('(')
            && word(previous.chars().next())
            && previous
                .chars()
                .next_back()
                .is_some_and(|last| word(Some(last)) || matches!(last, '>' | ']' | '?'))
            && !CALLS.contains(&previous)
    })
}

/// Whether `code` calls `test` or `it` with the title `name` as its first argument.
fn titled(code: &str, name: &str) -> bool {
    ['"', '\'', '`'].iter().any(|quote| {
        let literal = format!("{quote}{name}{quote}");
        code.match_indices(&literal).any(|(at, _)| {
            let call = code[..at].trim_end();
            call.strip_suffix('(').is_some_and(|call| {
                let call = call.trim_end();
                ["test", "it"].iter().any(|function| {
                    call.strip_suffix(function)
                        .is_some_and(|before| !word(before.chars().next_back()))
                })
            })
        })
    })
}

/// The links of the Tests column of the `## Emulated scenarios` table of the root page `text` at
/// `page`. A page without that table or column has none.
fn read_links(page: &str, text: &str) -> Vec<Link> {
    let Some((header, rows)) = section(text, SCENARIOS).and_then(|lines| table_in(text, &lines))
    else {
        return Vec::new();
    };
    let Some(column) = header.cells.iter().position(|cell| cell.trim() == TESTS) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| Some((row.line, *row.cells.get(column)?)))
        .flat_map(|(line, cell)| {
            cell_links(cell).into_iter().map(move |(shown, target)| {
                // Each cell and target is a slice of the page's text, so its address gives
                // its place.
                let start = target.as_ptr().addr() - text.as_ptr().addr();
                Link {
                    line,
                    test: test(page, shown, target),
                    target: target.to_owned(),
                    span: start..start + target.len(),
                }
            })
        })
        .collect()
}

/// The text and target of each inline link in the table cell `cell`, as written.
fn cell_links(cell: &str) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    let mut rest = cell;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let Some(middle) = after.find("](") else {
            break;
        };
        let tail = &after[middle + 2..];
        let Some(close) = tail.find(')') else {
            break;
        };
        found.push((&after[..middle], tail[..close].trim()));
        rest = &tail[close + 1..];
    }
    found
}

/// The test that a link with the text `shown` and the target `target` on the page at `page`
/// names, or what is wrong with the link.
fn test(page: &str, shown: &str, target: &str) -> Result<Test, String> {
    let (name, extension) = shown
        .strip_prefix('`')
        .and_then(|shown| shown.strip_suffix('`'))
        .and_then(|shown| shown.rsplit_once('.'))
        .filter(|(name, _)| !name.is_empty())
        .ok_or_else(|| {
            format!(
                "The link text {shown} isn't a test's name or title and its file's extension in code. Write it as `` `test_name.py` `` or `` `tags a build.js` ``."
            )
        })?;
    if !EXTENSIONS.contains(&extension) {
        return Err(format!(
            "The link text {shown} ends in .{extension}, which isn't a test file's extension. Use one of .{}.",
            EXTENSIONS.join(", .")
        ));
    }
    let (file, fragment) = target.split_once('#').unwrap_or((target, ""));
    let number = fragment
        .strip_prefix('L')
        .filter(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
        .and_then(|digits| digits.parse::<usize>().ok())
        .filter(|&number| number > 0)
        .ok_or_else(|| {
            format!(
                "The link {target} names no line. Link the line that defines the test, as `{file}#L<line>`."
            )
        })?;
    let file = links::resolve(page, file).ok_or_else(|| {
        format!("The link {target} leaves the repository. Link the test's source file.")
    })?;
    let linked = Path::new(&file)
        .extension()
        .and_then(|linked| linked.to_str())
        .unwrap_or_default();
    if linked != extension {
        return Err(format!(
            "The link text `{name}.{extension}` ends in .{extension}, but the link names {file}. Give the test's name with the extension of the file that defines it."
        ));
    }
    Ok(Test {
        name: name.to_owned(),
        extension: extension.to_owned(),
        file,
        number,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    const PAGE: &str = "docs/services/vault/README.md";
    const SOURCE: &str = "tests/acceptance/vault/run.py";
    const PYTHON: &str = "import vault\n\n\ndef test_peek():\n    vault.peek()\n";

    /// A root page whose scenarios table has one row, with `tests` in its Tests column.
    fn page(tests: &str) -> String {
        format!(
            "# Vault\n\n## Emulated scenarios\n\n| Scenario | What your test sees | Tests | |\n|---|---|---|---|\n| Peek | The message. | {tests} | |\n"
        )
    }

    fn messages(text: &str, sources: &[(&str, &str)]) -> Vec<String> {
        let sources: BTreeMap<String, String> = sources
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect();
        check(PAGE, text, &sources)
            .iter()
            .map(|finding| finding.message.clone())
            .collect()
    }

    #[test]
    fn a_link_to_the_defining_line_passes() {
        let cs = "public class Tests\n{\n    public async Task PeekAsync ()\n";
        let js =
            "import { test } from \"node:test\";\ntest('topics are listed', async () => {});\n";
        let rs = "#[test]\nfn topics_are_listed() {}\n";
        let text = page(
            "[`PeekAsync.cs`](../../../t/Program.cs#L3)<br>[`test_peek.py`](../../../tests/acceptance/vault/run.py#L4)<br>[`topics are listed.mjs`](../../../t/run.mjs#L2)<br>[`topics_are_listed.rs`](../../../t/a.rs#L2)",
        );

        assert_eq!(
            messages(
                &text,
                &[
                    (SOURCE, PYTHON),
                    ("t/Program.cs", cs),
                    ("t/run.mjs", js),
                    ("t/a.rs", rs)
                ]
            ),
            [""; 0]
        );
        assert_eq!(
            targets(PAGE, &text),
            ["t/Program.cs", SOURCE, "t/run.mjs", "t/a.rs"]
        );
    }

    #[test]
    fn the_tests_of_a_cell_follow_the_language_order() {
        let rs = "fn peek() {}\n";
        let text = page(
            "[`peek.rs`](../../../t/a.rs#L1)<br>[`test_peek.py`](../../../tests/acceptance/vault/run.py#L4)",
        );

        assert_eq!(
            messages(&text, &[(SOURCE, PYTHON), ("t/a.rs", rs)]),
            [
                "`test_peek.py` comes after `peek.rs`. Order the tests of the cell by language: .NET, Python, JavaScript, Java, Azure CLI, Rust, Shell."
            ]
        );
    }

    #[test]
    fn a_malformed_or_mismatched_link_is_reported() {
        for (tests, expected) in [
            (
                "[test_peek](../../../tests/acceptance/vault/run.py#L4)",
                "The link text test_peek isn't a test's name or title and its file's extension in code. Write it as `` `test_name.py` `` or `` `tags a build.js` ``.",
            ),
            (
                "[`test_peek.txt`](../../../tests/acceptance/vault/run.py#L4)",
                "The link text `test_peek.txt` ends in .txt, which isn't a test file's extension. Use one of .cs, .py, .js, .mjs, .ts, .rs, .sh, .java.",
            ),
            (
                "[`test_peek.py`](../../../tests/acceptance/vault/run.py)",
                "The link ../../../tests/acceptance/vault/run.py names no line. Link the line that defines the test, as `../../../tests/acceptance/vault/run.py#L<line>`.",
            ),
            (
                "[`test_peek.cs`](../../../tests/acceptance/vault/run.py#L4)",
                "The link text `test_peek.cs` ends in .cs, but the link names tests/acceptance/vault/run.py. Give the test's name with the extension of the file that defines it.",
            ),
            (
                "[`test_peek.py`](../../../tests/acceptance/vault/gone.py#L4)",
                "The link ../../../tests/acceptance/vault/gone.py#L4 names tests/acceptance/vault/gone.py, which Git doesn't track. Link the test's source file.",
            ),
            (
                "[`test_poke.py`](../../../tests/acceptance/vault/run.py#L4)",
                "tests/acceptance/vault/run.py doesn't define `test_poke`. Link the test that runs the scenario, by its name.",
            ),
        ] {
            assert_eq!(
                messages(&page(tests), &[(SOURCE, PYTHON)]),
                [expected],
                "{tests}"
            );
        }
    }

    #[test]
    fn a_stale_line_is_reported_and_fixed_only_when_one_line_defines_the_test() {
        let text = page("[`test_peek.py`](../../../tests/acceptance/vault/run.py#L1)");
        assert_eq!(
            messages(&text, &[(SOURCE, PYTHON)]),
            [
                "The link ../../../tests/acceptance/vault/run.py#L1 names a line that doesn't define the test, which line 4 does. Run `cargo xtask test-links` to update it."
            ]
        );
        let twice = format!("{PYTHON}\ndef test_peek():\n    pass\n");
        assert_eq!(
            messages(&text, &[(SOURCE, &twice)]),
            [
                "Line 1 of tests/acceptance/vault/run.py doesn't define `test_peek`, and lines 4, 7 each could. Link the line of the test that runs the scenario."
            ]
        );

        let scratch = Scratch::new("xtask", "test-links-fix");
        let root = scratch.0.clone();
        let source = root.join(SOURCE);
        fs::create_dir_all(source.parent().expect("the source has a folder"))
            .expect("the scratch folder is made");
        fs::write(&source, PYTHON).expect("the source is written");
        let (fixed, problems) = fix(&root, PAGE, &text);
        fs::write(&source, twice).expect("the source is written");
        let (unfixed, several) = fix(&root, PAGE, &text);
        scratch.remove().expect("the scratch folder is removed");

        assert_eq!(
            fixed,
            page("[`test_peek.py`](../../../tests/acceptance/vault/run.py#L4)")
        );
        assert_eq!(problems, []);
        assert_eq!(unfixed, text);
        assert_eq!(several.len(), 1);
    }

    #[test]
    fn a_link_to_a_call_of_the_test_is_stale_and_fixed_to_its_definition() {
        let source = "import vault\n\n\ndef test_peek():\n    vault.peek()\n\n\ntest_peek()\n";
        let text = page("[`test_peek.py`](../../../tests/acceptance/vault/run.py#L8)");
        assert_eq!(
            messages(&text, &[(SOURCE, source)]),
            [
                "The link ../../../tests/acceptance/vault/run.py#L8 names a line that doesn't define the test, which line 4 does. Run `cargo xtask test-links` to update it."
            ]
        );

        let scratch = Scratch::new("xtask", "test-links-call");
        let root = scratch.0.clone();
        let file = root.join(SOURCE);
        fs::create_dir_all(file.parent().expect("the source has a folder"))
            .expect("the scratch folder is made");
        fs::write(&file, source).expect("the source is written");
        let (fixed, problems) = fix(&root, PAGE, &text);
        scratch.remove().expect("the scratch folder is removed");

        assert_eq!(
            fixed,
            page("[`test_peek.py`](../../../tests/acceptance/vault/run.py#L4)")
        );
        assert_eq!(problems, []);
    }

    #[test]
    fn two_links_on_a_row_with_one_stale_destination_are_each_fixed() {
        let source =
            "import vault\n\n\ndef test_peek():\n    pass\n\n\ndef test_poke():\n    pass\n";
        let text = page(
            "[`test_peek.py`](../../../tests/acceptance/vault/run.py#L1)<br>[`test_poke.py`](../../../tests/acceptance/vault/run.py#L1)",
        );
        let scratch = Scratch::new("xtask", "test-links-shared");
        let root = scratch.0.clone();
        let file = root.join(SOURCE);
        fs::create_dir_all(file.parent().expect("the source has a folder"))
            .expect("the scratch folder is made");
        fs::write(&file, source).expect("the source is written");
        let (fixed, problems) = fix(&root, PAGE, &text);
        let spaced = page("[`test_poke.py`]( ../../../tests/acceptance/vault/run.py#L1 )");
        let (respaced, unfixed) = fix(&root, PAGE, &spaced);
        scratch.remove().expect("the scratch folder is removed");

        assert_eq!(
            fixed,
            page(
                "[`test_peek.py`](../../../tests/acceptance/vault/run.py#L4)<br>[`test_poke.py`](../../../tests/acceptance/vault/run.py#L8)"
            )
        );
        assert_eq!(problems, []);
        // A target written with spaces is rewritten where it is, spaces kept.
        assert_eq!(
            respaced,
            page("[`test_poke.py`]( ../../../tests/acceptance/vault/run.py#L8 )")
        );
        assert_eq!(unfixed, []);
    }

    #[test]
    fn a_destination_in_an_earlier_cell_is_left_and_the_test_link_is_fixed() {
        let stale = "../../../tests/acceptance/vault/run.py#L1";
        let row = |tests: &str| {
            format!(
                "# Vault\n\n## Emulated scenarios\n\n| Scenario | What your test sees | Tests | |\n|---|---|---|---|\n| [Peek]({stale}) | The message. | {tests} | |\n"
            )
        };
        let text = row(&format!("[`test_peek.py`]({stale})"));
        let scratch = Scratch::new("xtask", "test-links-earlier-cell");
        let root = scratch.0.clone();
        let file = root.join(SOURCE);
        fs::create_dir_all(file.parent().expect("the source has a folder"))
            .expect("the scratch folder is made");
        fs::write(&file, PYTHON).expect("the source is written");
        let (fixed, problems) = fix(&root, PAGE, &text);
        scratch.remove().expect("the scratch folder is removed");

        assert_eq!(
            fixed,
            row("[`test_peek.py`](../../../tests/acceptance/vault/run.py#L4)")
        );
        assert_eq!(problems, []);
    }

    #[test]
    fn a_commented_out_title_is_stale_and_fixed_to_its_definition() {
        let source = "import { test } from \"node:test\";\nsetup(); // test(\"tags a build\", async () => {});\ntest(\"tags a build\", async () => {});\n";
        let text = page("[`tags a build.mjs`](../../../t/run.mjs#L2)");
        assert_eq!(
            messages(&text, &[("t/run.mjs", source)]),
            [
                "The link ../../../t/run.mjs#L2 names a line that doesn't define the test, which line 3 does. Run `cargo xtask test-links` to update it."
            ]
        );

        let scratch = Scratch::new("xtask", "test-links-comment");
        let root = scratch.0.clone();
        let file = root.join("t/run.mjs");
        fs::create_dir_all(file.parent().expect("the source has a folder"))
            .expect("the scratch folder is made");
        fs::write(&file, source).expect("the source is written");
        let (fixed, problems) = fix(&root, PAGE, &text);
        scratch.remove().expect("the scratch folder is removed");

        assert_eq!(fixed, page("[`tags a build.mjs`](../../../t/run.mjs#L3)"));
        assert_eq!(problems, []);
    }

    #[test]
    fn a_trailing_comment_defines_nothing_and_a_quoted_marker_is_code() {
        for (line, name, extension) in [
            (
                "setup(); // test(\"tags a build\", async () => {});",
                "tags a build",
                "js",
            ),
            ("setup(); /* it('tags a build') */", "tags a build", "ts"),
            ("x = 1  # def test_peek():", "test_peek", "py"),
            ("peek(); // fn peek() {}", "peek", "rs"),
            ("Run(); /* static Task PeekAsync() */", "PeekAsync", "cs"),
            ("run(); /* void testDotKeys() */", "testDotKeys", "java"),
            ("echo hi # function peek {", "peek", "sh"),
        ] {
            assert!(!defines(line, name, extension), "{line}");
        }
        for (line, name, extension) in [
            (
                "test(\"GET http://x // y\", async () => {});",
                "GET http://x // y",
                "js",
            ),
            ("it('a /* b */ c', () => {}); // note", "a /* b */ c", "ts"),
            ("def test_peek(x=\"#\"):  # a comment", "test_peek", "py"),
            ("fn peek<'a>(s: &'a str) {} // a comment", "peek", "rs"),
            ("fn peek() { let c = '\"'; }", "peek", "rs"),
            (
                "static Task PeekAsync(string s = \"//\") // a comment",
                "PeekAsync",
                "cs",
            ),
        ] {
            assert!(defines(line, name, extension), "{line}");
        }
    }

    #[test]
    fn a_call_or_a_comment_defines_nothing() {
        for (line, name, extension) in [
            ("test_peek()", "test_peek", "py"),
            ("    result = test_peek(client)", "test_peek", "py"),
            ("# def test_peek():", "test_peek", "py"),
            ("    peek();", "peek", "rs"),
            ("// fn peek() {}", "peek", "rs"),
            ("await PeekAsync();", "PeekAsync", "cs"),
            ("    var result = await PeekAsync ();", "PeekAsync", "cs"),
            ("    return PeekAsync();", "PeekAsync", "cs"),
            ("    tests.PeekAsync();", "PeekAsync", "cs"),
            ("// static Task PeekAsync()", "PeekAsync", "cs"),
            ("        testDotKeys();", "testDotKeys", "java"),
            (
                "    Refused(400, \"x\", () => PeekAsync());",
                "PeekAsync",
                "cs",
            ),
            ("() -> testDotKeys()", "testDotKeys", "java"),
            ("x ? PeekAsync() : y", "PeekAsync", "cs"),
            ("peek();", "peek", "js"),
            ("// function peek() {", "peek", "js"),
            ("peek", "peek", "sh"),
            ("x=$(peek)", "peek", "sh"),
            ("# peek () {", "peek", "sh"),
        ] {
            assert!(!defines(line, name, extension), "{line}");
        }
        for (line, name, extension) in [
            ("async def test_peek(client):", "test_peek", "py"),
            ("    def test_peek(self):", "test_peek", "py"),
            ("pub async fn peek() {", "peek", "rs"),
            ("static async Task PeekAsync()", "PeekAsync", "cs"),
            (
                "public static async Task<int> PeekAsync(Fixture f)",
                "PeekAsync",
                "cs",
            ),
            (
                "private static void testDotKeys() throws Exception {",
                "testDotKeys",
                "java",
            ),
            ("byte[] PeekAsync()", "PeekAsync", "cs"),
            ("static Task? PeekAsync()", "PeekAsync", "cs"),
            ("async function peek() {", "peek", "js"),
            ("function peek {", "peek", "sh"),
        ] {
            assert!(defines(line, name, extension), "{line}");
        }
    }

    #[test]
    fn a_name_inside_another_word_defines_nothing() {
        assert!(defines("def test_peek():", "test_peek", "py"));
        assert!(defines("fn peek<T>() {}", "peek", "rs"));
        assert!(defines("peek () {", "peek", "sh"));
        assert!(!defines("def test_peek_all():", "test_peek", "py"));
        assert!(!defines("retest_peek()", "test_peek", "py"));
        assert!(!defines("x = 'peek'", "peek", "py"));
        assert!(defines("it(\"peek\", () => {", "peek", "ts"));
        assert!(defines(
            "  test( `tags a build`, async () => {",
            "tags a build",
            "js"
        ));
        assert!(!defines("x = \"peek\";", "peek", "ts"));
        assert!(!defines("retest(\"peek\")", "peek", "js"));
    }
}
