//! Reads the steps from a guide's fenced blocks, and matches what a command printed with the
//! output that the guide shows.

/// The command whose output shows the exit status of the command before it.
const STATUS_ECHO: &str = r#"echo "exit $?""#;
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
    /// The guide line that holds the command's `$ `.
    pub(super) line: usize,
    pub(super) text: String,
    pub(super) output: Vec<String>,
}

impl Command {
    pub(super) fn title(&self) -> &str {
        self.text.lines().next().unwrap_or_default()
    }
}

/// One fenced block that the check acts on.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    Commands {
        place: Place,
        commands: Vec<Command>,
        copy: Option<String>,
    },
    Background(Command),
    File {
        line: usize,
        name: String,
        contents: String,
    },
}

/// Reads the steps from the guide's fenced blocks, in order.
pub(super) fn parse(guide: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    let mut lines = guide
        .lines()
        .enumerate()
        .map(|(index, text)| (index + 1, text));
    while let Some((line, text)) = lines.next() {
        let Some(info) = text.strip_prefix("```") else {
            continue;
        };
        let mut body = Vec::new();
        let mut closed = false;
        for (_, inner) in lines.by_ref() {
            if inner.starts_with("```") {
                closed = true;
                break;
            }
            body.push(inner);
        }
        if !closed {
            return Err(format!("{line}: the block has no closing fence"));
        }
        if let Some(step) = step(line, info, &body)? {
            steps.push(step);
        }
    }
    Ok(steps)
}

/// Reads one block. Returns `None` for a block with only a language, which the check doesn't act
/// on.
fn step(line: usize, info: &str, body: &[&str]) -> Result<Option<Step>, String> {
    let mut place = Place::Machine;
    let (mut runnable, mut background) = (false, false);
    let (mut copy, mut file) = (None, None);
    let mut unknown = None;
    // The first word is the language, such as `console`.
    for word in info.split_whitespace().skip(1) {
        match word {
            "runnable" => runnable = true,
            "build" => place = Place::Build,
            "azure-cli" => place = Place::AzureCli,
            "background" => background = true,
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
    if let Some(name) = file {
        if runnable || background || copy.is_some() || place != Place::Machine || unknown.is_some()
        {
            return Err(format!("{line}: a file= block takes no other words"));
        }
        if name.is_empty() || name.contains('/') || name.starts_with('.') {
            return Err(format!(
                "{line}: file={name} is not a file name in the home directory"
            ));
        }
        let contents = body
            .iter()
            .fold(String::new(), |contents, text| contents + text + "\n");
        return Ok(Some(Step::File {
            line,
            name: name.to_owned(),
            contents,
        }));
    }
    if !runnable {
        // A word after the language means the author meant the check to act on the block, so a
        // misspelled `runnable` or `file=` must not skip it.
        return match info.split_whitespace().nth(1) {
            Some(word) => Err(format!(
                "{line}: the block has `{word}` but not `runnable` or `file=`"
            )),
            None => Ok(None),
        };
    }
    if let Some(word) = unknown {
        return Err(format!("{line}: unknown word `{word}` in a runnable block"));
    }
    let commands = commands(line, body)?;
    if background {
        if place != Place::Machine || copy.is_some() {
            return Err(format!(
                "{line}: a background block runs on the machine and copies nothing"
            ));
        }
        let [command] = <[Command; 1]>::try_from(commands).map_err(|commands: Vec<Command>| {
            format!(
                "{line}: a background block holds one command, not {}",
                commands.len()
            )
        })?;
        if command.output.is_empty() {
            return Err(format!(
                "{line}: a background block shows the output that tells the reader the command is ready"
            ));
        }
        return Ok(Some(Step::Background(command)));
    }
    if copy.is_some() && place != Place::Build {
        return Err(format!("{line}: copy= works only in a build block"));
    }
    Ok(Some(Step::Commands {
        place,
        commands,
        copy: copy.map(str::to_owned),
    }))
}

/// Splits a runnable block into its commands and their output.
fn commands(block: usize, body: &[&str]) -> Result<Vec<Command>, String> {
    let mut commands: Vec<Command> = Vec::new();
    let mut continued = false;
    for (offset, text) in body.iter().enumerate() {
        let line = block + 1 + offset;
        match (continued, commands.last_mut(), text.strip_prefix("$ ")) {
            (true, Some(command), _) => {
                command.text.push('\n');
                command.text.push_str(text);
                continued = text.ends_with('\\');
            }
            (_, _, Some(command)) => {
                continued = command.ends_with('\\');
                commands.push(Command {
                    line,
                    text: command.to_owned(),
                    output: Vec::new(),
                });
            }
            (_, Some(command), None) => command.output.push((*text).to_owned()),
            (_, None, None) => {
                return Err(format!(
                    "{line}: a runnable block starts with a command, a line that starts with `$ `"
                ));
            }
        }
    }
    if continued {
        let line = block + body.len();
        return Err(format!(
            "{line}: the command ends with `\\` on the block's last line"
        ));
    }
    if commands.is_empty() {
        return Err(format!("{block}: the runnable block holds no command"));
    }
    Ok(commands)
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

/// Whether the guide shows the exit status of `commands[index]`: the next command echoes it.
pub(super) fn status_shown(commands: &[Command], index: usize) -> bool {
    commands
        .get(index + 1)
        .is_some_and(|next| next.text == STATUS_ECHO)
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

```console runnable build copy=target/package
$ cargo xtask package
...
```

```shell
not run
```

```json file=seed.json
{\"a\": 1}
```

```console runnable background
$ azure-double start
Ready.
```

```console runnable
$ azure-double tenant list
ID
$ echo \"exit $?\"
exit 0
```

```console runnable azure-cli
$ az cloud set --name AzureDouble
```
";
        assert_eq!(
            parse(guide).unwrap(),
            vec![
                Step::Commands {
                    place: Place::Build,
                    commands: vec![Command {
                        line: 4,
                        text: "cargo xtask package".into(),
                        output: lines("..."),
                    }],
                    copy: Some("target/package".into()),
                },
                Step::File {
                    line: 12,
                    name: "seed.json".into(),
                    contents: "{\"a\": 1}\n".into(),
                },
                Step::Background(Command {
                    line: 17,
                    text: "azure-double start".into(),
                    output: lines("Ready."),
                }),
                Step::Commands {
                    place: Place::Machine,
                    commands: vec![
                        Command {
                            line: 22,
                            text: "azure-double tenant list".into(),
                            output: lines("ID"),
                        },
                        Command {
                            line: 24,
                            text: STATUS_ECHO.into(),
                            output: lines("exit 0"),
                        },
                    ],
                    copy: None,
                },
                Step::Commands {
                    place: Place::AzureCli,
                    commands: vec![Command {
                        line: 29,
                        text: "az cloud set --name AzureDouble".into(),
                        output: Vec::new(),
                    }],
                    copy: None,
                },
            ]
        );
    }

    #[test]
    fn the_getting_started_guide_parses_and_the_check_acts_on_every_block() {
        let guide = fs::read_to_string(workspace_root().join(GUIDE)).unwrap();
        let steps = parse(&guide).unwrap();
        let fences = guide.lines().filter(|line| line.starts_with("```")).count();
        assert_eq!(steps.len() * 2, fences);
    }

    #[test]
    fn a_line_that_ends_with_a_backslash_continues_the_command() {
        let guide =
            "```console runnable\n$ curl -sS \\\n  -X POST http://127.0.0.1:7400/\n404\n```\n";
        let steps = parse(guide).unwrap();
        let Step::Commands { commands, .. } = &steps[0] else {
            panic!("{steps:?}");
        };
        assert_eq!(
            commands,
            &vec![Command {
                line: 2,
                text: "curl -sS \\\n  -X POST http://127.0.0.1:7400/".into(),
                output: lines("404"),
            }]
        );
    }

    #[test]
    fn a_malformed_block_is_refused_with_its_line() {
        for (guide, error) in [
            (
                "text\n```console runnable\nexit 0\n```\n",
                "3: a runnable block starts with a command, a line that starts with `$ `",
            ),
            (
                "```console runnable\n```\n",
                "1: the runnable block holds no command",
            ),
            (
                "```console runnable backgroud\n$ true\n```\n",
                "1: unknown word `backgroud` in a runnable block",
            ),
            (
                "```console runnable\n$ true\n",
                "1: the block has no closing fence",
            ),
            (
                "```console runnable background\n$ azure-double start\n```\n",
                "1: a background block shows the output that tells the reader the command is ready",
            ),
            (
                "```console runnable background\n$ a\nA\n$ b\nB\n```\n",
                "1: a background block holds one command, not 2",
            ),
            (
                "```console runnable copy=target\n$ true\n```\n",
                "1: copy= works only in a build block",
            ),
            (
                "```json file=../seed.json\n{}\n```\n",
                "1: file=../seed.json is not a file name in the home directory",
            ),
            (
                "```json runnable file=seed.json\n{}\n```\n",
                "1: a file= block takes no other words",
            ),
            (
                "```console runnable\n$ true\n$ curl -sS \\\n```\n",
                "3: the command ends with `\\` on the block's last line",
            ),
            (
                "```console runable\n$ true\n```\n",
                "1: the block has `runable` but not `runnable` or `file=`",
            ),
            (
                "```json fiel=seed.json\n{}\n```\n",
                "1: the block has `fiel=seed.json` but not `runnable` or `file=`",
            ),
            (
                "```console background\n$ azure-double start\nReady.\n```\n",
                "1: the block has `background` but not `runnable` or `file=`",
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

    #[test]
    fn a_command_may_fail_only_where_the_guide_shows_its_status() {
        let commands = [
            Command {
                line: 1,
                text: "false".into(),
                output: Vec::new(),
            },
            Command {
                line: 2,
                text: STATUS_ECHO.into(),
                output: lines("exit 1"),
            },
            Command {
                line: 3,
                text: "false".into(),
                output: Vec::new(),
            },
        ];
        assert!(status_shown(&commands, 0));
        assert!(!status_shown(&commands, 1));
        assert!(!status_shown(&commands, 2));
    }
}
