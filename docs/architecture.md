# Emulator architecture

This page describes the code of the Azure Double emulators as it exists in the repository: the Rust workspace, its crates, and how they relate. The [factory design](design/factory.md) describes the factory that builds the emulators. The [documentation overview](overview.md) links to every other page.

## Workspace

Azure Double is one Cargo workspace, defined in the root [Cargo.toml](../Cargo.toml). The workspace members are every crate under [crates](../crates) plus [xtask](../xtask). The [lint fixtures](../tests/lint-fixtures) crate sits outside the workspace, so its deliberate lint violations never fail a workspace build. The [state store experiment](../experiments/state-store) also sits outside it, so its SQLite dependency never enters the emulator's dependency graph.

The graph shows the workspace members, the code outside the workspace, and how they relate:

```mermaid
graph LR
    subgraph workspace["Cargo workspace"]
        cli["azure-double<br/>command-line program"]
        xtask["xtask<br/>development tasks"]
        state["azure-double-state<br/>versioned state engine"]
    end
    experiment["experiments/state-store<br/>excluded from the workspace"]
    fixtures["tests/lint-fixtures<br/>excluded from the workspace"]
    portal["portal<br/>static pages, built with Node.js"]
    policy["Cargo.toml and clippy.toml<br/>lint policy"]
    xtask -- "runs Clippy on" --> fixtures
    xtask -- "builds" --> portal
    xtask -- "reads workspace lints from" --> policy
    policy -- "applies to" --> cli
    policy -- "applies to" --> xtask
    policy -- "applies to" --> state
    experiment -- "chose the design of" --> state
```

| Crate | Path | Role |
|---|---|---|
| `azure-double` | [crates/azure-double](../crates/azure-double) | The command-line program. [src/cli.rs](../crates/azure-double/src/cli.rs) parses the arguments and writes help, the version, or a usage error. [src/banner.rs](../crates/azure-double/src/banner.rs) draws the banner above the help on an interactive terminal. The [CLI guide](cli.md) shows its output. |
| `azure-double-state` | [crates/azure-double-state](../crates/azure-double-state) | The versioned state engine: one environment's entries, written under HTTP-style preconditions without locks. The [state engine](#state-engine) section below describes it. |
| `xtask` | [xtask](../xtask) | Development tasks, run as `cargo xtask <task>`. The [xtask page](xtask.md) describes each task. |
| `lint-fixtures` | [tests/lint-fixtures](../tests/lint-fixtures) | Deliberately incorrect code that proves each lint in the policy fires. |

The [portal](../portal) folder sits outside the Cargo workspace. Its `build.mjs` renders static pages that identify the local test environment and bundles the [Fluent UI](https://github.com/microsoft/fluentui) link component into one local script. The [portal page](portal.md) shows the pages, and the [portal README](../portal/README.md) describes building and checking them.

The workspace pins its toolchain in [rust-toolchain.toml](../rust-toolchain.toml) and its formatting in [rustfmt.toml](../rustfmt.toml).

## State engine

The standalone `azure-double-state` crate provides the state engine's `Store`, in [crates/azure-double-state/src/lib.rs](../crates/azure-double-state/src/lib.rs). No other crate depends on it. A store maps keys to values, and each successful put gets a new version, the way a service issues an `ETag`. Every write carries a precondition on the entry's current version, so a write based on a stale read fails with `PreconditionFailed` and changes nothing. A snapshot captures the whole store, and restore or reset replaces it in one step.

This section is the starting point for the state engine. The [state store design](design/state-store.md) covers the rest:

- [Why the store keeps its state in memory](design/state-store.md#decision), measured against SQLite.
- [Versions and preconditions](design/state-store.md#versions-and-preconditions), with the HTTP header each precondition matches.
- [Concurrency](design/state-store.md#concurrency): how a write proceeds without locks.
- [Tests](design/state-store.md#tests): what each test checks.

The crate's API documentation is in its source, and `cargo doc -p azure-double-state --open` renders it. The `Store` documentation has an example that creates a store, writes with a precondition, and reads the entry back. The example runs as a doc test.

## Test the state engine

The reference model in [support/model.rs](../crates/azure-double-state/tests/support/model.rs) is the specification. When the engine and the model disagree, fix the engine.

Run the crate's tests from the repository root. [state_conditional_write.rs](../crates/azure-double-state/tests/state_conditional_write.rs) checks each precondition, restores, a snapshot from another store, and concurrent writers, [linearizability.rs](../crates/azure-double-state/tests/linearizability.rs) checks concurrent histories under thousands of thread schedules, and [reference_model.rs](../crates/azure-double-state/tests/reference_model.rs) compares the store with a [model](../crates/azure-double-state/tests/support/model.rs) of the same behavior over 1024 generated operation sequences. This run is shortened after the command; the cut lines compile the dependencies:

```console
$ cargo test --locked -p azure-double-state
...
    Finished `test` profile [unoptimized + debuginfo] target(s) in 9.01s
     Running unittests src/lib.rs (target/debug/build/azure-double-state/79d65cfe827e8c2f/out/azure_double_state-79d65cfe827e8c2f)

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running tests/linearizability.rs (target/debug/build/azure-double-state/bfdd62177aaa5441/out/linearizability-bfdd62177aaa5441)

running 3 tests
test conditional_writes_on_one_version_are_linearizable ... ok
test unconditional_writes_to_different_keys_are_linearizable ... ok
test restore_and_reset_during_writes_are_linearizable ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.97s

     Running tests/reference_model.rs (target/debug/build/azure-double-state/290a951185743619/out/reference_model-290a951185743619)

running 1 test
test store_matches_the_reference_model ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.99s

     Running tests/state_conditional_write.rs (target/debug/build/azure-double-state/19a536e3ca925256/out/state_conditional_write-19a536e3ca925256)

running 8 tests
test absent_precondition_fails_when_the_entry_exists ... ok
test exists_and_matches_fail_when_the_entry_is_absent ... ok
test matching_version_writes_and_issues_a_new_version ... ok
test saved_version_matches_immediately_after_restore ... ok
test store_rejects_a_snapshot_of_another_store ... ok
test stale_version_fails_and_leaves_state_unchanged ... ok
test version_discarded_by_a_restore_never_matches_a_later_write ... ok
test concurrent_writers_with_one_version_have_one_winner ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Doc-tests azure_double_state

running 1 test
test crates/azure-double-state/src/lib.rs - Store (line 195) ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

all doctests ran in 0.33s; merged doctests compilation took 0.31s
$ echo "exit $?"
exit 0
```

A failing reference-model sequence is reduced to a minimal one and printed, and a failing linearizability run prints the schedule that reproduces it. Both tests start from a fixed seed. To check other sequences, set `PROPTEST_RNG_SEED` to another number, and to check other schedules, set `SHUTTLE_RANDOM_SEED`.

## Lint policy

The `[workspace.lints]` table in [Cargo.toml](../Cargo.toml) applies to every member. It forbids unsafe code, warns on missing documentation, and turns on the Clippy `pedantic` and `cargo` groups plus selected restriction lints. The continuous integration build treats every warning as an error.

[clippy.toml](../clippy.toml) bans types and methods that break a design principle:

- **[No locks](design/principles.md#p9-no-locks).** `Mutex`, `RwLock`, `Condvar`, `OnceLock`, and `LazyLock` are disallowed types. Shared state uses ownership, a channel, or an atomic version check.
- **[Tests control every input](design/principles.md#p7-tests-control-every-input).** `SystemTime::now`, `Instant::now`, and their `elapsed` methods are disallowed. Code reads time from an injected clock.

The [dependency policy](dependency-policy.md) in [deny.toml](../deny.toml) covers the crates the workspace depends on: their licenses, versions, sources, and security advisories. The [design principles](design/principles.md) define both principles. The `cargo xtask lint-fixtures` task proves that each lint in the policy still fires; the [xtask page](xtask.md#cargo-xtask-lint-fixtures) shows its output.
