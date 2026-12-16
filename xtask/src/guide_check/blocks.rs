//! Reads the steps from a guide's fenced blocks, and matches what a command printed with the
//! output that the guide shows.

/// In a line of shown output, stands for any text, such as a time that differs on every run.
const ANY_TEXT: &str = "[..]";

/// Where the commands of a block run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Build,
    Machine,
    AzureCli,
}

/// One command and the output the guide shows for it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Command {
    /// The guide line that holds the command's first line.
    pub(super) line: usize,
    pub(super) text: String,
    pub(super) output: Vec<String>,
}

impl Command {
    pub(super) fn title(&self) -> &str {
        self.text.lines().next().unwrap_or_default()
    }
}

/// One fenced block that the check acts on, with the output block after it.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    Run {
        place: Place,
        command: Command,
        copy: Option<String>,
    },
    Background(Command),
    File {
        line: usize,
        name: String,
        contents: String,
    },
    /// A command for Windows, which the check doesn't run.
    Windows {
        line: usize,
    },
}

/// One fenced block: the line of its opening fence, its info string, and the lines inside it.
struct Block<'a> {
    line: usize,
    info: &'a str,
    body: Vec<&'a str>,
}

impl Block<'_> {
    /// The words after the language, such as `runnable`.
    fn words(&self) -> impl Iterator<Item = &str> {
        self.info.split_whitespace().skip(1)
    }

    fn is_output(&self) -> bool {
        self.words().any(|word| word == "output")
    }
}

/// Reads the steps from the guide's fenced blocks, in order.
pub(super) fn parse(guide: &str) -> Result<Vec<Step>, String> {
    let mut blocks = blocks(guide)?.into_iter().peekable();
    let mut steps = Vec::new();
    while let Some(block) = blocks.next() {
        if block.is_output() {
            return Err(output_alone(&block));
        }
        let output = blocks.next_if(Block::is_output);
        if let Some(step) = step(&block, output.as_ref())? {
            steps.push(step);
        } else if let Some(output) = output {
            return Err(output_alone(&output));
        }
    }
    // A guide whose blocks the check can't read would otherwise pass without running anything.
    if !steps
        .iter()
        .any(|step| matches!(step, Step::Run { .. } | Step::Background(_)))
    {
        return Err(
            "1: the guide has no runnable block, so the check would run nothing".to_owned(),
        );
    }
    Ok(steps)
}

fn output_alone(block: &Block<'_>) -> String {
    if block.words().count() > 1 {
        format!("{}: an output block takes no other words", block.line)
    } else {
        format!(
            "{}: an output block follows a runnable or windows block",
            block.line
        )
    }
}

/// Splits the guide into its fenced blocks. As in Markdown, a fence may be indented, as in a
/// numbered step, the lines inside lose as many leading spaces as the opening fence has, and a
/// closing fence has at least as many backticks as the opening fence and nothing after them.
fn blocks(guide: &str) -> Result<Vec<Block<'_>>, String> {
    let mut blocks = Vec::new();
    let mut lines = guide
        .lines()
        .enumerate()
        .map(|(index, text)| (index + 1, text));
    while let Some((line, text)) = lines.next() {
        let (indent, ticks, info) = fence(text);
        if ticks < 3 {
            continue;
        }
        let mut body = Vec::new();
        let mut closed = false;
        for (_, inner) in lines.by_ref() {
            let (_, length, rest) = fence(inner);
            if length >= ticks && rest.is_empty() {
                closed = true;
                break;
            }
            let spaces = inner.len() - inner.trim_start_matches(' ').len();
            body.push(&inner[spaces.min(indent)..]);
        }
        if !closed {
            return Err(format!("{line}: the block has no closing fence"));
        }
        blocks.push(Block { line, info, body });
    }
    Ok(blocks)
}

/// Splits a line into its indentation, the number of backticks that follow, and the rest.
fn fence(text: &str) -> (usize, usize, &str) {
    let rest = text.trim_start_matches(' ');
    let after = rest.trim_start_matches('`');
    (
        text.len() - rest.len(),
        rest.len() - after.len(),
        after.trim(),
    )
}

/// Reads one block and the output block after it. Returns `None` for a block with only a
/// language, which the check doesn't act on.
fn step(block: &Block<'_>, output: Option<&Block<'_>>) -> Result<Option<Step>, String> {
    let line = block.line;
    if let Some(output) = output
        && output.words().count() > 1
    {
        return Err(output_alone(output));
    }
    let shown = output.map_or_else(Vec::new, |output| {
        output.body.iter().map(|&text| text.to_owned()).collect()
    });
    let mut place = Place::Machine;
    let (mut runnable, mut background, mut windows) = (false, false, false);
    let (mut copy, mut file) = (None, None);
    let mut unknown = None;
    for word in block.words() {
        match word {
            "runnable" => runnable = true,
            "build" => place = Place::Build,
            "azure-cli" => place = Place::AzureCli,
            "background" => background = true,
            "windows" => windows = true,
            _ => {
                if let Some(directory) = word.strip_prefix("copy=") {
                    copy = Some(directory);
                } else if let Some(name) = word.strip_prefix("file=") {
                    file = Some(name);
                } else {
                    unknown = unknown.or(Some(word));
                }
            }
        }
    }
    let words = block.words().count();
    if let Some(name) = file {
        if words > 1 {
            return Err(format!("{line}: a file= block takes no other words"));
        }
        if name.is_empty() || name.contains('/') || name.starts_with('.') {
            return Err(format!(
                "{line}: file={name} is not the name of a file in the folder where the commands run"
            ));
        }
        if let Some(output) = output {
            return Err(output_alone(output));
        }
        let contents = block
            .body
            .iter()
            .fold(String::new(), |contents, text| contents + text + "\n");
        return Ok(Some(Step::File {
            line,
            name: name.to_owned(),
            contents,
        }));
    }
    if windows {
        if words > 1 {
            return Err(format!("{line}: a windows block takes no other words"));
        }
        return Ok(Some(Step::Windows { line }));
    }
    if !runnable {
        // A word after the language means the author meant the check to act on the block, so a
        // misspelled `runnable` or `file=` must not skip it.
        return match block.words().next() {
            Some(word) => Err(format!(
                "{line}: the block has `{word}` but not `runnable`, `file=`, or `windows`"
            )),
            None => Ok(None),
        };
    }
    if let Some(word) = unknown {
        return Err(format!("{line}: unknown word `{word}` in a runnable block"));
    }
    let command = command(line, &block.body, shown)?;
    if background {
        if place != Place::Machine || copy.is_some() {
            return Err(format!(
                "{line}: a background block runs on the machine and copies nothing"
            ));
        }
        if output.is_none() {
            return Err(format!(
                "{line}: a background block has an output block that shows when the command is ready"
            ));
        }
        return Ok(Some(Step::Background(command)));
    }
    if copy.is_some() && place != Place::Build {
        return Err(format!("{line}: copy= works only in a build block"));
    }
    Ok(Some(Step::Run {
        place,
        command,
        copy: copy.map(str::to_owned),
    }))
}

/// Reads the one command of a runnable block, which a line that ends with `\` continues.
fn command(block: usize, body: &[&str], output: Vec<String>) -> Result<Command, String> {
    let Some(first) = body.first().filter(|text| !text.trim().is_empty()) else {
        return Err(format!("{block}: the runnable block holds no command"));
    };
    if first.starts_with("$ ") {
        return Err(format!(
            "{}: a runnable block holds the command without a `$ ` prompt, so a reader can copy it",
            block + 1
        ));
    }
    let mut text = String::new();
    for (offset, line) in body.iter().enumerate() {
        if offset > 0 {
            if !text.ends_with('\\') {
                return Err(format!(
                    "{}: a runnable block holds one command; put the next command in its own block",
                    block + 1 + offset
                ));
            }
            text.push('\n');
        }
        text.push_str(line);
    }
    if text.ends_with('\\') {
        return Err(format!(
            "{}: the command ends with `\\` on the block's last line",
            block + body.len()
        ));
    }
    Ok(Command {
        line: block + 1,
        text,
        output,
    })
}

/// Whether `printed` matches the lines the guide shows, where a `...` line stands for any number
/// of lines and `[..]` within a line for any text.
pub(super) fn matches(shown: &[String], printed: &str) -> bool {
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
    use std::fs;

    use super::*;
    use crate::guide_check::GUIDE;
    use crate::workspace_root;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn runnable_blocks_become_steps_in_order_and_other_blocks_are_skipped() {
        let guide = "\
# Guide

```bash runnable build copy=target/package
cargo xtask package
```

```console output
...
```

```shell
not run
```

```json file=seed.json
{\"a\": 1}
```

```bash runnable background
azure-double start
```

```console output
Ready.
```

```bash runnable
azure-double tenant list
```

```console output
ID
```

```bash runnable azure-cli
az cloud set --name AzureDouble
```

```powershell windows
cargo install --locked --path crates/azure-double
```

```console output
Installed.
```
";
        assert_eq!(
            parse(guide).unwrap(),
            vec![
                Step::Run {
                    place: Place::Build,
                    command: Command {
                        line: 4,
                        text: "cargo xtask package".into(),
                        output: lines("..."),
                    },
                    copy: Some("target/package".into()),
                },
                Step::File {
                    line: 15,
                    name: "seed.json".into(),
                    contents: "{\"a\": 1}\n".into(),
                },
                Step::Background(Command {
                    line: 20,
                    text: "azure-double start".into(),
                    output: lines("Ready."),
                }),
                Step::Run {
                    place: Place::Machine,
                    command: Command {
                        line: 28,
                        text: "azure-double tenant list".into(),
                        output: lines("ID"),
                    },
                    copy: None,
                },
                Step::Run {
                    place: Place::AzureCli,
                    command: Command {
                        line: 36,
                        text: "az cloud set --name AzureDouble".into(),
                        output: Vec::new(),
                    },
                    copy: None,
                },
                Step::Windows { line: 39 },
            ]
        );
    }

    #[test]
    fn the_getting_started_guide_parses_with_a_build_a_background_command_and_windows_commands() {
        let guide = fs::read_to_string(workspace_root().join(GUIDE)).unwrap();
        let steps = parse(&guide).unwrap();
        assert!(steps.iter().any(|step| matches!(
            step,
            Step::Run {
                place: Place::Build,
                copy: Some(_),
                ..
            }
        )));
        assert!(steps.iter().any(|step| matches!(step, Step::Background(_))));
        assert!(
            steps
                .iter()
                .any(|step| matches!(step, Step::Windows { .. }))
        );
    }

    #[test]
    fn a_fence_in_a_numbered_step_is_read_without_its_indentation() {
        let guide = "\
1. Start it:

   ```bash runnable background
   azure-double start
   ```

   ```console output
   Ready.

     Portal  http://127.0.0.1:7400/
   ```

2. Write a file:

   ````markdown file=notes.md
   ```bash
   true
   ```
   ````
";
        assert_eq!(
            parse(guide).unwrap(),
            vec![
                Step::Background(Command {
                    line: 4,
                    text: "azure-double start".into(),
                    output: vec![
                        "Ready.".into(),
                        String::new(),
                        "  Portal  http://127.0.0.1:7400/".into(),
                    ],
                }),
                Step::File {
                    line: 15,
                    name: "notes.md".into(),
                    contents: "```bash\ntrue\n```\n".into(),
                },
            ]
        );
    }

    #[test]
    fn a_line_that_ends_with_a_backslash_continues_the_command() {
        let guide = "```bash runnable\ncurl -sS \\\n  -X POST http://127.0.0.1:7400/\n```\n\n```console output\n404\n```\n";
        assert_eq!(
            parse(guide).unwrap(),
            vec![Step::Run {
                place: Place::Machine,
                command: Command {
                    line: 2,
                    text: "curl -sS \\\n  -X POST http://127.0.0.1:7400/".into(),
                    output: lines("404"),
                },
                copy: None,
            }]
        );
    }

    #[test]
    fn a_malformed_block_is_refused_with_its_line() {
        for (guide, error) in [
            (
                "text\n```bash runnable\n$ true\n```\n",
                "3: a runnable block holds the command without a `$ ` prompt, so a reader can copy it",
            ),
            (
                "```bash runnable\n```\n",
                "1: the runnable block holds no command",
            ),
            (
                "```bash runnable\ntrue\nfalse\n```\n",
                "3: a runnable block holds one command; put the next command in its own block",
            ),
            (
                "```bash runnable backgroud\ntrue\n```\n",
                "1: unknown word `backgroud` in a runnable block",
            ),
            (
                "```bash runnable\ntrue\n",
                "1: the block has no closing fence",
            ),
            (
                "```bash runnable\ntrue\n```bash\n",
                "1: the block has no closing fence",
            ),
            (
                "# Guide\n\n```json file=seed.json\n{}\n```\n\n```powershell windows\nGet-Date\n```\n",
                "1: the guide has no runnable block, so the check would run nothing",
            ),
            (
                "```bash runnable background\nazure-double start\n```\n",
                "1: a background block has an output block that shows when the command is ready",
            ),
            (
                "```bash runnable background build\nazure-double start\n```\n```console output\nReady.\n```\n",
                "1: a background block runs on the machine and copies nothing",
            ),
            (
                "```bash runnable copy=target\ntrue\n```\n",
                "1: copy= works only in a build block",
            ),
            (
                "```json file=../seed.json\n{}\n```\n",
                "1: file=../seed.json is not the name of a file in the folder where the commands run",
            ),
            (
                "```json runnable file=seed.json\n{}\n```\n",
                "1: a file= block takes no other words",
            ),
            (
                "```bash runnable\ncurl -sS \\\n```\n",
                "2: the command ends with `\\` on the block's last line",
            ),
            (
                "```bash runable\ntrue\n```\n",
                "1: the block has `runable` but not `runnable`, `file=`, or `windows`",
            ),
            (
                "```json fiel=seed.json\n{}\n```\n",
                "1: the block has `fiel=seed.json` but not `runnable`, `file=`, or `windows`",
            ),
            (
                "```bash background\nazure-double start\n```\n",
                "1: the block has `background` but not `runnable`, `file=`, or `windows`",
            ),
            (
                "```powershell windows runnable\ncargo install\n```\n",
                "1: a windows block takes no other words",
            ),
            (
                "```console output\nok\n```\n",
                "1: an output block follows a runnable or windows block",
            ),
            (
                "```bash\nsudo tdnf install -y git\n```\n\n```console output\nok\n```\n",
                "5: an output block follows a runnable or windows block",
            ),
            (
                "```json file=seed.json\n{}\n```\n```console output\nok\n```\n",
                "4: an output block follows a runnable or windows block",
            ),
            (
                "```bash runnable\ntrue\n```\n```console output\nA\n```\n```console output\nB\n```\n",
                "7: an output block follows a runnable or windows block",
            ),
            (
                "```bash runnable\ntrue\n```\n```console output runnable\nok\n```\n",
                "4: an output block takes no other words",
            ),
        ] {
            assert_eq!(parse(guide), Err(error.to_owned()), "{guide}");
        }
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
