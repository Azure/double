# Dependency policy

Every crate that Azure Double builds on becomes part of what its users run. The dependency policy keeps that set small, licensed for reuse, and free of known vulnerabilities. [deny.toml](../deny.toml) defines the policy, and `cargo xtask deny` checks every crate in `Cargo.lock` against it with [cargo-deny](https://github.com/EmbarkStudios/cargo-deny). The check includes the dependencies of optional features, so enabling a feature can't bring in a crate that the policy hasn't checked.

## What the policy checks

| Check | A crate fails when |
|---|---|
| Licenses | Its license expression can't be satisfied by MIT or Apache-2.0 alone. MIT is the workspace's own license. |
| Bans | Two versions of one crate appear anywhere in the graph, including development and build dependencies, unless the policy lists the extra version as an [allowed duplicate](#allowed-duplicate-versions). A dependency also fails when it uses the version requirement `*`. Path dependencies between unpublished crates are exempt from the wildcard rule. |
| Sources | It comes from a registry other than crates.io, or from a Git repository. A published crates.io version never changes. |
| Advisories | The [RustSec advisory database](https://github.com/rustsec/advisory-db) lists a vulnerability for it, marks it unmaintained or unsound, or its version is yanked. |

The advisory check reads the database already on disk and never downloads it. The task prints the commit of the database it read, so each run records which advisories it checked. cargo-deny rejects a database downloaded more than 90 days ago.

## Allowed duplicate versions

Each extra version of a crate is one more crate to review and update, so the bans check rejects a second version. The `skip` list in the `[bans]` table of [deny.toml](../deny.toml) allows a few exact older versions beside the newer ones the rest of the graph uses. Each entry names one crate at one version, so a second version of any other crate still fails the check. Each entry's `reason` gives the chain of version requirements that needs the older version.

The list holds the older `rand`, `rand_core`, `getrandom`, and `windows-sys` versions that the [shuttle](https://docs.rs/shuttle) test scheduler needs. Shuttle is a development dependency of `azure-double-state`, so these versions never reach the emulator itself.

Allow a duplicate only when no newer version of the crate that needs it accepts the version the rest of the graph uses. To add an entry:

1. Run `cargo tree --locked --duplicates --edges all --target all` to see each duplicated crate and the crates that require each version.
2. Add `{ crate = "<name>@<version>", reason = "<chain of requirements>" }` to the `skip` list.
3. Run `cargo xtask deny` and check that the summary shows `bans ok`.
4. Remove the entry when the crate that needs the older version moves to the newer one.

## Run the check

The [contribution guide](../CONTRIBUTING.md#build-and-check-the-rust-workspace) lists the tools to install and the downloads the check needs. Then run the task from the repository root. When every crate passes, it prints the advisory database commit and one result per check, and exits with status 0:

```console
$ cargo xtask deny
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.02s
     Running `target/debug/xtask deny`
Advisory database commit: 9af89d8dc6de67777f9d58b78106c8add835ea2b
advisories ok, bans ok, licenses ok, sources ok
$ echo "exit $?"
exit 0
```

`--manifest-path` checks another manifest against the same policy. When a crate breaks the policy, cargo-deny names the crate, the rule, and the path that brought the crate in. The summary marks the failing check, and the task exits with status 1. This run checks a test fixture whose dependency uses the GPL-3.0 license:

```console
$ cargo xtask deny --manifest-path tests/deny-fixtures/disallowed-license/Cargo.toml
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.02s
     Running `target/debug/xtask deny --manifest-path tests/deny-fixtures/disallowed-license/Cargo.toml`
Advisory database commit: 9af89d8dc6de67777f9d58b78106c8add835ea2b
error[rejected]: failed to satisfy license requirements
  ┌─ /tmp/work/tests/deny-fixtures/disallowed-license/gpl-dependency/Cargo.toml:6:12
  │
6 │ license = "GPL-3.0-only"
  │            ━━━━━━━━━━━━
  │            │
  │            rejected: license is not explicitly allowed
  │
  ├ GPL-3.0-only - GNU General Public License v3.0 only:
  ├   - OSI approved
  ├   - FSF Free/Libre
  ├   - Copyleft
  ├ gpl-dependency v0.1.0
    └── disallowed-license v0.1.0

warning[license-not-encountered]: license was not encountered
   ┌─ /tmp/work/deny.toml:27:6
   │
27 │     "Apache-2.0",
   │      ━━━━━━━━━━ unmatched license allowance

advisories ok, bans ok, licenses FAILED, sources ok
cargo deny check failed with exit status: 4
$ echo "exit $?"
exit 1
```

When the advisory database is missing, the task stops before the check and asks you to run `cargo deny fetch db`.

## Fix a failing check

The summary line marks the failing check, as in `licenses FAILED`. This table says how to fix each failure, and when to change `deny.toml` instead. Submit a change to `deny.toml` as the [contribution guide](../CONTRIBUTING.md#build-and-check-the-rust-workspace) describes.

| Failing check | Fix | Change `deny.toml` instead when |
|---|---|---|
| `licenses` | Use a crate, or a version of it, whose license MIT or Apache-2.0 satisfies. | The dependency is needed and its license is permissive. Allow the license in the pull request that adds the dependency, with a comment naming that dependency. |
| `sources` | Depend on a published crates.io version instead of a Git repository or another registry. | Never. Every crate comes from crates.io, where a published version never changes. |
| `advisories` | Update to a version that the advisory lists as fixed, or to one that isn't yanked. If no such version exists, replace the crate. | The advisory can't affect how Azure Double uses the crate. Add its ID to `ignore` in the `[advisories]` table, with a comment that says why. |
| `bans`, two versions | Update the dependencies that bring in the older version so they agree on one. `cargo tree --duplicates` shows the paths that bring in each version. | No released versions agree yet. Add the older version to `skip` in the `[bans]` table, with a comment naming the dependency that needs it. |
| `bans`, wildcard | Give the dependency a version requirement. | Never. A `*` requirement accepts any future release. |

## Test the check

The tests in [xtask/tests/deny.rs](../xtask/tests/deny.rs) run the task on the workspace and on fixtures in [tests/deny-fixtures](../tests/deny-fixtures), one for each way a crate can break the policy. Each run gets a new directory under the system temporary directory, with its own Cargo home and a small advisory database and index built by the test, so the results don't depend on the database on your machine. Each fixture run copies `tests/deny-fixtures` into that directory and checks its copy of the fixture.

Cargo and cargo-deny read `.cargo/config.toml` in every directory above the one they run in, so a file there can point crates.io at a mirror the test didn't build. When a directory above a run holds a `.cargo/config.toml`, the test fails with a message that names the file. Move the temporary directory with `TMPDIR`, or `TMP` on Windows, or move the checkout, so that no such file sits above it.

```console
$ cargo test --locked -p xtask --test deny
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.02s
     Running tests/deny.rs (target/debug/build/xtask/5d8a803e6381f4b2/out/deny-5d8a803e6381f4b2)

running 15 tests
test deny_reports_missing_advisory_database ... ok
test deny_accepts_relative_manifest_path ... ok
test deny_rejects_yanked_version ... ok
test deny_rejects_git_source ... ok
test deny_rejects_wildcard ... ok
test deny_rejects_duplicate_versions ... ok
test deny_checks_optional_features ... ok
test deny_rejects_transitive_advisory ... ok
test deny_rejects_alternate_registry ... ok
test deny_rejects_advisory ... ok
test deny_rejects_disallowed_license ... ok
test deny_passes_on_workspace ... ok
test deny_prints_the_commit_its_check_read_after_a_refresh ... ok
test deny_stops_when_the_database_changes_during_every_check ... ok
test overlapping_runs_of_one_fixture_both_complete ... ok

test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.23s

$ echo "exit $?"
exit 0
```

## Change the policy

The [contribution guide](../CONTRIBUTING.md#build-and-check-the-rust-workspace) says how to submit a change to `deny.toml`.
