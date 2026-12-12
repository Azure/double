# Review a change for contribution rules

The contribution-review check reads the commits between two revisions and reports two things a reviewer needs before reading any code. First, it lists each changed file that sets rules for agents or contributors, such as `AGENTS.md`, an agent definition, or a CI workflow. A maintainer approves those changes, because a change to a rule changes how every later change is made. Second, for each package whose code changed, it names the test and documentation updates in the same change and says which of the two is missing.

The check looks only at file paths. It confirms that a test update and a documentation update are present. Whether they cover the changed behavior is for the reviewer to decide by reading them.

## Run the check

From the root of a Git repository, build the check and compare a branch with the branch it will merge into:

```powershell
cargo build --locked -p factory-contribution-review-check --bin contribution-review
target/debug/contribution-review --base main --head HEAD
```

The check compares head with its *merge base*: the last commit that head and base share. Changes made on base after head branched off aren't part of the review. The check writes a Markdown report to standard output.

| Exit code | Meaning |
|---|---|
| 0 | Every package with a code change also has a test update and a documentation update, or no code changed. |
| 1 | A package's code changed without a test update, a documentation update, or both. The check also exits with 1 when Git can't resolve a revision or isn't available. |
| 2 | The arguments are wrong. |

Rule changes don't change the exit code. They're listed for a maintainer whatever the code result is.

## Read the report

The report has up to three sections, in this order. A section is left out when it would be empty.

```markdown
## Maintainer review required

- `AGENTS.md` (modified): contributor instructions

## Code changes

### `crates/widget`

- Code: `crates/widget/src/lib.rs`
- Tests: `crates/widget/tests/count.rs`
- Documentation: none
- Result: incomplete, missing a documentation update.

## Other changes

- `Cargo.lock` (modified)
```

**Maintainer review required** lists each changed rule file with what happened to it and the kind of rule it holds:

| Kind | Paths |
|---|---|
| contributor instructions | `AGENTS.md` in any directory |
| agent instructions | `.github/copilot-instructions.md` and files under `.github/instructions/` |
| agent definition | files under `.github/agents/`, files named `*.agent.md`, and Markdown files under an `agents` directory |
| skill | files under a `skills` directory |
| agent hook | files under `.github/hooks/`, and files under a `hooks` directory inside `factory/` |
| plugin manifest | `plugin.json` and files under `.github/plugin/` |
| code owners | `CODEOWNERS` |
| CI workflow and its permissions | files under `.github/workflows/` |
| project principles, project values | `docs/design/principles.md` and `docs/design/values.md` |
| lint or toolchain rules | `clippy.toml`, `rustfmt.toml`, `deny.toml`, and `rust-toolchain.toml`, with or without a leading dot, and `rust-toolchain` |

Files under a `tests`, `test`, or `fixtures` directory are test data and set no rule. `AGENTS.md` is the exception: it sets rules in any directory. A rule file that is program source, such as a hook script, also counts as code below.

**Code changes** has one section for each package whose program source changed. A *package* is a directory that holds a `Cargo.toml`, `package.json`, `go.mod`, `pyproject.toml`, `pom.xml`, or `*.csproj` file, in either revision. Code belongs to the innermost package that contains it. The repository root is a package too, shown as "Repository root".

- A file is a test when it's under a `tests`, `test`, `scenarios`, or `fixtures` directory, or when its name ends with `_test`, `_tests`, `.test`, or `.spec` before the extension, or starts with `test_`.
- A file is documentation when it's under the top-level `docs` directory or has a `.md`, `.markdown`, `.rst`, or `.adoc` extension. Rule files never count as documentation.
- A test or documentation file counts for a package when it's in that package or in a package that contains it. A change to the repository's own README counts for every package. A change to another package's README doesn't.

**Other changes** lists every remaining changed file, such as manifests, lockfiles, and data, and any test or documentation file that no code change uses.

## Limits

- The check reads paths only. A rule written inside another file, such as a `[lints]` table in `Cargo.toml`, isn't flagged.
- A renamed file appears as a deleted path and an added path, so each name is classified on its own.
- Deleting code counts as a code change, so removing a function asks for test and documentation updates like changing one.
