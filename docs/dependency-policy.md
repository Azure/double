# Dependency policy

Every crate that Azure Double builds on becomes part of what its users run. The dependency policy keeps that set small, licensed for reuse, and free of known vulnerabilities. [deny.toml](../deny.toml) defines the policy, and `cargo xtask deny` checks every crate in `Cargo.lock` against it with [cargo-deny](https://github.com/EmbarkStudios/cargo-deny). The check includes the dependencies of optional features, so enabling a feature can't bring in a crate that the policy hasn't checked.

## What the policy checks

| Check | A crate fails when |
|---|---|
| Licenses | Its license expression can't be satisfied by MIT, Apache-2.0, Unicode-3.0, Zlib, and MIT-0. MIT is the workspace's own license. `unicode-ident`, which serde's derive macros use, requires Unicode-3.0 beside MIT or Apache-2.0 for its tables derived from the Unicode Character Database. `foldhash`, which the factory runner's YAML reader uses, is licensed under Zlib. `borrow-or-share`, which the JSON Schema validator of the factory's prompts check uses through `fluent-uri`, is licensed under MIT-0, which is MIT without the condition to include the copyright and permission notice in copies. |
| Bans | Two versions of one crate appear anywhere in the graph, including development and build dependencies, unless the policy lists the extra version as an [allowed duplicate](#allowed-duplicate-versions). A dependency also fails when it uses the version requirement `*`. Path dependencies between unpublished crates are exempt from the wildcard rule. |
| Sources | It comes from a registry other than crates.io, or from a Git repository. A published crates.io version never changes. |
| Advisories | The [RustSec advisory database](https://github.com/rustsec/advisory-db) lists a vulnerability for it, marks it unmaintained or unsound, or its version is yanked. |

The advisory check reads the database already on disk and never downloads it. The task prints the commit of the database it read, so each run records which advisories it checked. cargo-deny rejects a database downloaded more than 90 days ago.

## Allowed duplicate versions

Each extra version of a crate is one more crate to review and update, so the bans check rejects a second version. The `skip` list in the `[bans]` table of [deny.toml](../deny.toml) allows a few exact older versions beside a newer version of the same crate. Each entry names one crate at one version, so any other version of that crate, and a second version of any other crate, still fails the check. This section is the one place that explains each entry.

Version 0.9 of the [shuttle](https://docs.rs/shuttle) test scheduler requires the four older versions below, while the rest of the graph uses newer ones. The list lets shuttle be a development dependency of `azure-double-state`, whose [linearizability tests](design/state-store.md#tests) use it. Development dependencies never reach the emulator itself.

| Allowed version | Why shuttle 0.9 needs it | Newer version beside it |
|---|---|---|
| `rand` 0.8.8 | shuttle requires `rand` ^0.8.6. | `rand` 0.10 |
| `rand_core` 0.6.4 | shuttle requires `rand_core` ^0.6.4. | `rand_core` 0.10 |
| `getrandom` 0.2.17 | `rand_core` 0.6 requires `getrandom` ^0.2. | `getrandom` 0.4 |
| `windows-sys` 0.59.0 | shuttle requires `corosensei` ^0.3.1, which requires `windows-sys` ^0.59.0 on Windows. | `windows-sys` 0.61 |

Version 0.30 of the [stateright](https://docs.rs/stateright) model checker requires one more older version. `factory-runner-model`, the [executable model](design/factory.md#reference-models-and-generated-tests) of the factory runner's recovery and spending protocol, uses stateright, and no emulator crate depends on that model. stateright 0.30 also requires `rand` ^0.8.5, so the `rand`, `rand_core`, and `getrandom` entries above stay until both shuttle and stateright move to `rand` 0.10. The model uses stateright 0.30 rather than 0.31 because 0.31 requires `rand` ^0.9, which would add a third version of `rand`, `rand_core`, and `getrandom`.

| Allowed version | Why stateright 0.30 needs it | Newer version beside it |
|---|---|---|
| `hashbrown` 0.14.5 | stateright requires `dashmap` ^5.5.0, which requires `hashbrown` ^0.14. `dashmap` 6, which stateright 0.31 requires, also requires `hashbrown` ^0.14. | `hashbrown` 0.17, which the factory runner's YAML reader uses through `hashlink` |

Allow a duplicate only when no newer version of the crate that needs it accepts the version the rest of the graph uses. To add an entry:

1. Run `cargo tree --locked --duplicates --edges all --target all` to see each duplicated crate and the crates that require each version.
2. Add `"<name>@<version>"` to the `skip` list, and add a row with the chain of requirements that needs it to the table for the crate that needs it.
3. Add the version to the [allowed-duplicates](../tests/deny-fixtures/allowed-duplicates) fixture, and run `cargo xtask deny` and the [tests](#test-the-check).
4. Remove the entry and its row when the crate that needs the older version moves to the newer one.

The allowed-duplicates fixture depends on each allowed version and the newer version beside it, and the check passes:

```console
$ cargo xtask deny --manifest-path tests/deny-fixtures/allowed-duplicates/Cargo.toml
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.02s
     Running `target/debug/xtask deny --manifest-path tests/deny-fixtures/allowed-duplicates/Cargo.toml`
warning[license-not-encountered]: license was not encountered
   ┌─ /tmp/work/deny.toml:27:6
   │
27 │     "Apache-2.0",
   │      ━━━━━━━━━━ unmatched license allowance

warning[license-not-encountered]: license was not encountered
   ┌─ /tmp/work/deny.toml:37:6
   │
37 │     "MIT-0",
   │      ━━━━━ unmatched license allowance

warning[license-not-encountered]: license was not encountered
   ┌─ /tmp/work/deny.toml:30:6
   │
30 │     "Unicode-3.0",
   │      ━━━━━━━━━━━ unmatched license allowance

warning[license-not-encountered]: license was not encountered
   ┌─ /tmp/work/deny.toml:33:6
   │
33 │     "Zlib",
   │      ━━━━ unmatched license allowance

advisories ok, bans ok, licenses ok, sources ok
Advisory database commit: 9af89d8dc6de67777f9d58b78106c8add835ea2b
$ echo "exit $?"
exit 0
```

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

warning[license-not-encountered]: license was not encountered
   ┌─ /tmp/work/deny.toml:37:6
   │
37 │     "MIT-0",
   │      ━━━━━ unmatched license allowance

warning[license-not-encountered]: license was not encountered
   ┌─ /tmp/work/deny.toml:30:6
   │
30 │     "Unicode-3.0",
   │      ━━━━━━━━━━━ unmatched license allowance

warning[license-not-encountered]: license was not encountered
   ┌─ /tmp/work/deny.toml:33:6
   │
33 │     "Zlib",
   │      ━━━━ unmatched license allowance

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

The tests in [xtask/tests/deny.rs](../xtask/tests/deny.rs) run the task on the workspace and on fixtures in [tests/deny-fixtures](../tests/deny-fixtures), one for each way a crate can break the policy. Two fixtures test the [allowed duplicate versions](#allowed-duplicate-versions): one with each allowed pair passes, and one with an unlisted older `rand` fails with a duplicate error that names `rand`. Each run gets a new directory under the system temporary directory, with its own Cargo home and a small advisory database and index built by the test, so the results don't depend on the database on your machine. Each fixture run copies `tests/deny-fixtures` into that directory and checks its copy of the fixture.

Cargo and cargo-deny read `.cargo/config.toml` in every directory above the one they run in, so a file there can point crates.io at a mirror the test didn't build. When a directory above a run holds a `.cargo/config.toml`, the test fails with a message that names the file. Move the temporary directory with `TMPDIR`, or `TMP` on Windows, or move the checkout, so that no such file sits above it.

```console
$ cargo test --locked -p xtask --test deny
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.58s
     Running tests/deny.rs (target/debug/build/xtask/5d8a803e6381f4b2/out/deny-5d8a803e6381f4b2)

running 17 tests
test deny_reports_missing_advisory_database ... ok
test deny_rejects_alternate_registry ... ok
test deny_rejects_git_source ... ok
test deny_rejects_advisory ... ok
test deny_allows_listed_duplicate_versions ... ok
test deny_rejects_disallowed_license ... ok
test deny_rejects_wildcard ... ok
test deny_rejects_unlisted_duplicate_version ... ok
test deny_accepts_relative_manifest_path ... ok
test deny_checks_optional_features ... ok
test deny_rejects_transitive_advisory ... ok
test deny_rejects_duplicate_versions ... ok
test deny_rejects_yanked_version ... ok
test deny_prints_the_commit_its_check_read_after_a_refresh ... ok
test deny_stops_when_the_database_changes_during_every_check ... ok
test overlapping_runs_of_one_fixture_both_complete ... ok
test deny_passes_on_workspace ... ok

test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.21s

$ echo "exit $?"
exit 0
```

## Update dependencies

Dependabot proposes new versions of the crates the workspace depends on in pull requests. CI runs `cargo xtask ci`, which includes `cargo xtask deny`, on each proposal. When a Dependabot pull request fails `cargo xtask deny`, fix it as the [failing check table](#fix-a-failing-check) describes, or close it and say why in a comment. The [contribution guide](../CONTRIBUTING.md#continuous-integration) describes its schedule.

## Change the policy

The [contribution guide](../CONTRIBUTING.md#build-and-check-the-rust-workspace) says how to submit a change to `deny.toml`.
