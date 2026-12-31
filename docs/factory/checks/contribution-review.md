# Review a change for contribution rules

The contribution-review check reads the commits between two revisions and reports two things a reviewer needs before reading any code. First, it lists each changed file that sets rules for agents or contributors, such as `AGENTS.md`, an agent definition, or a CI workflow. A maintainer approves those changes, because a change to a rule changes how every later change is made. Second, for each package whose code changed, it names the test and documentation updates in the same change and says which of the two is missing.

Without `--since`, the check looks only at file paths. With `--since`, it also compares where the branch changed each file. It confirms that a test update and a documentation update are present. Whether they cover the changed behavior is for the reviewer to decide by reading them. The check is one of the [factory checks](../README.md#checks-and-required-artifacts), and its code is in [factory/checks/contribution-review](../../../factory/checks/contribution-review).

## Run the check

From the root of a Git repository, build the check and compare a branch with the branch it will merge into:

```powershell
cargo build --locked -p factory-contribution-review-check --bin contribution-review
target/debug/contribution-review --base main --head HEAD
```

The check compares head with its *merge base*: the last commit that head and base share. Changes made on base after head branched off aren't part of the review. The check writes a Markdown report to standard output and any error to standard error.

| Exit code | Meaning |
|---|---|
| 0 | Every package with a code change also has a test update and a documentation update, or no code changed. |
| 1 | A package's code changed without a test update, a documentation update, or both. The check also exits with 1 when Git can't resolve a revision or isn't available, and prints the reason on standard error, such as `` `main` isn't a commit in this repository ``. |
| 2 | The arguments are wrong: `--base` or `--head` is missing, repeated, or has no value, `--since` or `--since-base` is repeated or has no value, `--since-base` is given without `--since`, or another argument is given. The check prints its usage line on standard error. |

Rule changes don't change the exit code. They're listed for a maintainer whatever the code result is.

## Review a fix

Add `--since <revision>`, the head that the previous review read, to review only what the fix changed:

```powershell
target/debug/contribution-review --base main --head HEAD --since <previously reviewed head>
```

The report names the earlier head in a line after the revision line. The rule has four parts:

- The earlier branch change, from the merge base of base and the earlier head to the earlier head, is applied to the merge base of base and head, as `git merge-tree --write-tree --merge-base=<earlier merge base> <merge base> <earlier head>` does. The result is what head would be if the fix had changed nothing. Changes that came from base through a rebase or a merge are already in head's merge base, so they match on both sides and never count.
- A file is in the fix when head differs from that result at the path, or when applying the earlier change conflicts there, so a fix that only moves an added line is in the fix, and so is a file the fix reverts to base. A file that only base changed isn't. When a rebase or merge resolved an overlapping change by hand, Git reports a conflict and the file is listed.
- Code, test, and documentation completeness is judged on those files alone, so a fix that changes code needs its own test update and documentation update.
- Maintainer review required still lists every rule file the branch changes from its merge base with base, whether or not the fix touched it, because a maintainer approves the whole pull request in every round.

When base was rewritten since the earlier review, for example a stacked pull request's lower branch was force-pushed, the merge base of base and the earlier head can be older than the base the earlier review read, and the old base's own commits would count as part of the earlier change. Add `--since-base <revision>`, the base the earlier review read, to start the earlier change there instead. It must be in the earlier head's history: otherwise the check exits with 1 and says so on standard error.

```powershell
target/debug/contribution-review --base main --head HEAD --since <previously reviewed head> --since-base <previously reviewed base>
```

An unknown `--since` or `--since-base` revision fails like an unknown `--base`. The `--since` option needs Git 2.40 or later, which added `merge-tree --write-tree --merge-base=`. A path where applying the earlier change conflicts is shown as `conflicted` under other changes, even when the fix also changed it, and never counts as a test or documentation update. A fix with no changes reports `The fix changed no files.`

## Read the report

The report opens with a heading and a line that names both revisions and their merge base. Up to three sections follow, in this order. A section is left out when it would be empty. When head and its merge base hold the same files, the report says `No files changed.` instead.

The following run uses a fictional repository with one Rust crate, `crates/widget`. The `count-two` branch changes `AGENTS.md`, the crate's code and its test, and `Cargo.lock`, but not the crate's README:

```console
PS> target/debug/contribution-review --base main --head count-two
# Contribution review

Head `count-two` (614ca8d) compared with base `main` (a7222ab), from their merge base a7222ab.

## Maintainer review required

These files set rules that agents or contributors follow. A maintainer approves each change before it merges.

- `AGENTS.md` (modified): contributor instructions

## Code changes

### `crates/widget`

- Code: `crates/widget/src/lib.rs`
- Tests: `crates/widget/tests/count.rs`
- Documentation: none
- Result: incomplete, missing a documentation update.

## Other changes

- `Cargo.lock` (modified)
PS> $LASTEXITCODE
1
```

**Maintainer review required** lists each changed rule file with what happened to it and the kind of rule it holds. This table is the complete list of paths the check flags. Step 4 of the [contribution review skill](../../../.github/skills/contribution-review/SKILL.md#review-the-contribution) names the kinds of changes that need the maintainer line in general terms. Its list of files for the workflow warning is a different one. That list has files this check doesn't flag, such as `CLAUDE.md`, the factory's prompts, and `action.yml`, and leaves out files this check flags, such as lint and toolchain rules.

| Kind | Paths |
|---|---|
| contributor instructions | `AGENTS.md` in any directory |
| agent instructions | `.github/copilot-instructions.md` and files under `.github/instructions/` |
| agent definition | files under `.github/agents/`, files named `*.agent.md`, and Markdown files under an `agents` directory |
| skill | files under a `skills` directory |
| agent hook | files under `.github/hooks/`, and files under a `hooks` directory inside `factory/` |
| plugin manifest | `plugin.json`, files under `.github/plugin/`, and files under a `.claude-plugin` directory |
| code owners | `CODEOWNERS` |
| CI workflow and its permissions | files under `.github/workflows/` |
| project principles, project values | `docs/design/principles.md` and `docs/design/values.md` |
| lint or toolchain rules | `clippy.toml` and `rustfmt.toml`, with or without a leading dot, and `deny.toml`, `rust-toolchain.toml`, and `rust-toolchain` |
| editor settings | `.editorconfig` |
| contributor guidelines, code of conduct, security policy | `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, and `SECURITY.md` in the repository root, `docs`, or `.github` |
| pull request template | `pull_request_template` with any extension or none, such as `.md` or `.txt`, in the repository root, `docs`, or `.github`, and files under a `PULL_REQUEST_TEMPLATE` directory in one of those |
| issue template | files under an `ISSUE_TEMPLATE` directory in the repository root, `docs`, or `.github`, including `config.yml`, which configures the template chooser |

GitHub reads contributor guidelines, the code of conduct, the security policy, and issue and pull request templates only from the repository root, `docs`, and `.github` ([community health files](https://docs.github.com/en/communities/setting-up-your-project-for-healthy-contributions/creating-a-default-community-health-file), [pull request templates](https://docs.github.com/en/communities/using-templates-to-encourage-useful-issues-and-pull-requests/creating-a-pull-request-template-for-your-repository)), so a file with one of those names inside a package is ordinary documentation. The check matches those names regardless of case, as GitHub does for pull request templates. Files under a `tests`, `test`, or `fixtures` directory are test data and set no rule. `AGENTS.md` is the exception: it sets rules in any directory. A rule file that is program source, such as a hook script, also counts as code below.

**Code changes** has one section for each package whose program source changed. A *package* is a directory that holds a `Cargo.toml`, `package.json`, `go.mod`, `pyproject.toml`, `pom.xml`, or `*.csproj` file, in either revision. Code belongs to the innermost package that contains it. The repository root is a package too, shown as "Repository root".

- A file is a test when it's under a `tests`, `test`, `scenarios`, or `fixtures` directory, or when its name ends with `_test`, `_tests`, `.test`, or `.spec` before the extension, or starts with `test_`.
- A file is documentation when it's under the top-level `docs` directory or has a `.md`, `.markdown`, `.rst`, or `.adoc` extension. Rule files never count as documentation, and neither does a root `CHANGELOG.md` when reviewing a repository that has one: release notes don't document a package's code.
- A documentation file counts for a package when it's in that package or in a package that contains it. A change to the repository's own README counts for every package. A change to another package's README doesn't.
- A test file counts for a package when it's in that package or in a package between it and the repository root. A test in the repository root package counts only for root code, so a change to root fixtures doesn't satisfy a package inside the root.

**Other changes** lists every remaining changed file, such as manifests, lockfiles, the root `CHANGELOG.md`, and data, and any test or documentation file that no code change uses. Deleted tests and documentation appear here with the label `deleted` and don't count as updates. An added replacement can count under **Code changes**.

The layout is fixed: the same headings in the same order, and one `- ` line for each file, so an agent reads the report as reliably as a person does. The exit code carries the result.

## Limits

- The check reads paths only. A rule written inside another file, such as a `[lints]` table in `Cargo.toml`, isn't flagged.
- A renamed file appears as a deleted path and an added path, so each name is classified on its own.
- Deleting code counts as a code change, so removing a function asks for test and documentation updates like changing one.
