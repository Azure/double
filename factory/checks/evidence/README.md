# Evidence check

`evidence` checks that a pull request description shows how a factory workflow run produced the change. The description includes the output of `runner summary` for the run, as [Show what happened in a pull request](../../runner/README.md#show-what-happened-in-a-pull-request) describes. The check reads the run's record and fails unless the description shows, under the run's heading:

- each runner command the record keeps, in the order it ran, as `runner summary` prints it: `start`, `run`, `supply`, `authorize`, `settle`, `revalidate`, and `pin`, each with what it did, when, and every argument, and under `revalidate`, each step it checked again and the steps it sent back to pending;
- the state the run ended in;
- each action taken after the run ended, in the order it was taken, with any commits it replaced and the commit it produced, or `Actions after the run ended: none.` when the record keeps none.

The check calls each of these a piece: one command with its lines, the `Terminal state:` line, or one action with its commit.

Each action's commit must be one the pull request adds: the head contains it and the base doesn't. Four other cases pass:

- The pull request is a layer of a [stack](../../../docs/factory/README.md#delivering-services-in-a-pull-request-stack), you give the stack options, and the commit is in the stack: the stack head contains it and the trunk doesn't. The report lists the action under `other_layers`.
- The run is delivered in two pull requests that aren't one stack, such as when a reviewer moves part of it out of the stack. Give the other pull request's head as `--other-head`. The commit passes when that head contains it and the trunk doesn't. Without the stack options, the base stands in for the trunk. The report lists the action under `other_pull_request`.
- The other pull request has landed, and this one's evidence is checked again on the new trunk. Give the other pull request's head as `--other-head` and the commit its base pointed to when it merged as `--other-base`. The commit passes when that head contains it, the last commit that head shares with that base doesn't, and the trunk has it: the commit itself, as a fast-forward or a merge commit lands it; a commit with the same changes, as a rebase merge lands it; or one commit with all of the other pull request's changes, as a squash merge lands it. A squash commit counts only when its changes match the other pull request's whole diff line for line, so a squash that resolved conflicts or met changed lines nearby needs `runner act --supersedes` instead. A trunk commit that isn't one of the other pull request's commits doesn't pass. The report lists the action under `other_pull_request`, with how it landed.
- A later action replaced the commit, as [`runner act --supersedes`](../../runner/README.md#show-what-happened-in-a-pull-request) records, and every action that replaced it passes. A replacement that was itself replaced passes the same way.

A run still marked running hasn't reached a terminal state, so its evidence fails even when the description shows everything else.

## Usage

Run the check from a checkout of the repository that holds the pull request's commits:

```sh
cargo run --locked -p factory-evidence-check -- --body <file> --state <directory> --run <run-id> --base <revision> --head <revision> [--stack-head <revision> --trunk <revision>] [--other-head <revision> [--other-base <revision>]]
```

- `--body` is the pull request description, as a Markdown file.
- `--state` is the runner's state directory, the one the run's commands name with `--state`.
- `--run` is the run's ID.
- `--base` and `--head` are the pull request's base and head revisions, such as `origin/main` and `HEAD`.
- `--stack-head` and `--trunk` are for a layer of a stack, and are given together. `--stack-head` is the head of the top layer, which must contain `--head`. `--trunk` is the branch the bottom layer targets, such as `origin/main`, and must not contain `--head`. An upper layer's base already holds the layers below it, so the base can't stand in for the trunk.
- `--other-head` is the head of the other pull request that delivers part of the run. The pull request's head, or the stack head with the stack options, must not contain it. Give the check for that pull request this pull request's head, or its stack head, as `--other-head` in turn.
- `--other-base` says that the other pull request has landed, and is the commit its base pointed to when it landed, not the branch. Give it with `--other-head`. `gh pr view <number> --json baseRefOid` gives that commit, and `git fetch origin refs/pull/<number>/head` fetches the head GitHub keeps for a merged pull request. A pull request merged while behind its base has a base its head doesn't contain, so the check counts the other pull request's commits from the last commit the two share, which the report gives as `other_fork_point`. The pull request's head may then contain the other head, as it does after a merge commit.

Each option is given once. A description that shows several runs has a heading for each; run the check once per run.

## Report

The check prints one JSON report on standard output:

```json
{
  "run": "queue-messages-1",
  "version": 10,
  "state": "completed",
  "base": "<full commit ID>",
  "head": "<full commit ID>",
  "commands": 5,
  "actions": 2,
  "problems": []
}
```

`version` is the record version the check read, which is the newest. `state` is the run's terminal state as the summary names it, and `interrupted` for a run still marked running. `commands` and `actions` count what the record keeps. With the stack options, the report also gives the full IDs of `trunk` and `stack_head`, and `other_layers` lists each action whose commit is in another layer, in the same form as a problem. When later actions replaced a commit outside the pull request and its stack, and they pass, `replaced` lists it in the same form, with why it is outside and the actions that replaced it. With `--other-head`, the report also gives its full ID as `other_head`, with `--other-base` as `other_base` and the last commit it shares with the other head as `other_fork_point`, and `other_pull_request` lists each action whose commit is in the other pull request, in the same form. None of these lists fails the check.

The check can't verify what you pass as `--trunk`, `--stack-head`, `--other-head`, and `--other-base`. A reviewer compares `trunk` and `stack_head` in the report with the stack's target branch and the head of its top pull request, and `other_head` and `other_base` with the head and base of the pull request the description links: `other_base` is the commit `--other-base` names, which matches its `baseRefOid`. `other_fork_point` is derived, and is the same commit unless that pull request merged while behind its base; the check counts the other pull request's changes from it. Once that pull request has merged, a reviewer expects `other_base` in the report: without it, the check doesn't verify that the trunk has the other pull request's commits. The check also doesn't verify that a replacement relates to the commit it replaces: that is what the operator recorded, so a reviewer reads `replaced`.

Each problem has a `kind`, a `subject`, and a `message` that quotes the lines the description needs:

| Kind | Subject | The description or record |
|---|---|---|
| `heading` | `heading` | has no heading that reads ``### Workflow run `<run-id>` `` as a line by itself. The check then looks for the other pieces in the whole description. |
| `command` | `command <n>` | doesn't show the record's command `<n>`, with what it did and when, as the summary prints it, or shows it only before a command that ran ahead of it. |
| `command` | `commands` | keeps no runner commands, so it can't show how the run started. |
| `terminal` | `terminal state` | doesn't show the run's `Terminal state:` line. The message also quotes any other `Terminal state:` line the section shows. |
| `terminal` | `status` | says the run is still running. |
| `action` | `action <n>` | doesn't show the record's action `<n>`, with its commit, or shows it only before an action taken ahead of it. |
| `action` | `actions` | keeps no actions after the run ended, and the description doesn't show the `Actions after the run ended: none.` line. |
| `commit` | `action <n>` | names a commit for action `<n>` that isn't in this repository, that the head doesn't contain, or that the base already contains, and that neither the stack, the other pull request, nor a later action makes pass. |

The check exits 0 when it finds no problems and 1 when it finds any. It also exits 1 with `{"error": "..."}` when it can't check, such as when the record is unreadable or a revision isn't a commit. A missing, repeated, or unknown option is a usage error, with exit status 2.

## How it matches

Each piece matches only as whole lines, byte for byte, after Windows line endings are read as `\n`. Commands match in the order they ran and actions in the order they were taken: each must come after the one ahead of it.

The run's section starts at its heading and ends at the next heading of level 1, 2, or 3. The check finds headings with a CommonMark parser, with GitHub's tables and footnotes turned on. So a heading in a list item or a quote ends the section, and a `#` line in a code block or an HTML block doesn't. A line that would be a `Workflow run` heading of level 1 to 3 also ends the section, even inside a code block, so another run's evidence never counts. GitHub's renderer can read unusual Markdown differently from the parser. The check reads the description's source text, so evidence inside an HTML comment counts even though GitHub doesn't show it. Evidence in a footnote also counts where it's written, though GitHub shows it at the end of the page, or not at all when nothing refers to the footnote. That includes a line straight after a footnote's `[^name]:` line with no blank line between them.

The check gets each piece from the runner's library, [`evidence.rs`](../../runner/src/evidence.rs), which `runner summary` also prints from, so a piece is always byte for byte what the summary shows: the program by its name, the run's state directory as `STATE`, its working directory as `WORKDIR`, any other absolute path as `<path>`, and an argument with whitespace in quotes. Both folders come from the record, so the pieces don't depend on who runs the check or where. A description never needs a real path, and one that shows a real path where the summary prints `STATE`, `WORKDIR`, or `<path>` fails. A summary edited by hand no longer matches its record.

The record keeps each action's full commit ID. Rebasing or squashing those commits gives them new IDs. Record each new commit with `runner act --supersedes`, naming the commit it replaces, unless the other pull request landed them, which `--other-base` covers.

## Tests

`cargo test --locked -p factory-evidence-check` runs the check against a Git repository and a state directory it builds for each case. The record and the description in `tests/fixtures` use the runner's format, and the description's summary is the one `runner summary` prints for that record.
