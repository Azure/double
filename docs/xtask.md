# Development tasks

`cargo xtask` runs the repository's development tasks. The alias in [.cargo/config.toml](../.cargo/config.toml) runs the [xtask](../xtask) crate, so the tasks need no extra install. This page has one section for each task.

## Run a task

Run `cargo xtask <task>` from the repository root. Without a task name, `cargo xtask` prints the list of tasks and exits with status 1:

```console
$ cargo xtask
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask`
Usage: cargo xtask <task>

Tasks:
  deny           Check dependency licenses, bans, sources, and advisories
                 against deny.toml and print the advisory database commit.
                 --manifest-path <Cargo.toml> checks another manifest
  lint-fixtures  Check that Clippy reports exactly the expected lints for each
                 fixture in tests/lint-fixtures
  portal-assets  Build the static portal in portal/dist
  run            Manage one worktree's hermetic run (cargo xtask run for usage)
$ echo "exit $?"
exit 1
```

## cargo xtask deny

This task checks every crate in `Cargo.lock` against the [dependency policy](dependency-policy.md) in [deny.toml](../deny.toml). To check another manifest against the same policy, add `--manifest-path <path to Cargo.toml>` after `deny`. The policy page shows its output and the tests that cover it.

## cargo xtask lint-fixtures
The [lint policy](architecture.md#lint-policy) works only while each lint in it still fires. This task proves that it does. It runs Clippy with the workspace lint configuration on the [lint fixtures](../tests/lint-fixtures), a crate of deliberately incorrect code outside the workspace. Each fixture file names every lint it expects on its own `// expect-lint:` line. The task fails when Clippy reports a different set for any file, so a missing lint is a failure even when another file produces the same lint.

When every fixture matches, the task prints one `ok` line per file and exits with status 0:

```console
$ cargo xtask lint-fixtures
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.02s
     Running `target/debug/xtask lint-fixtures`
ok src/async_everywhere.rs: clippy::unused_async
ok src/clone_habit.rs: clippy::clone_on_ref_ptr, clippy::implicit_clone
ok src/condvar.rs: clippy::disallowed_types
...
ok src/unit_error.rs: clippy::result_unit_err
$ echo "exit $?"
exit 0
```

When a fixture and Clippy disagree, the task marks the file `FAILED`, prints one finding per difference, and exits with status 1. In this run the `expect-lint` line was deleted from `src/mutex.rs`:

```console
$ sed -i '/expect-lint/d' tests/lint-fixtures/src/mutex.rs
$ echo "exit $?"
exit 0
$ cargo xtask lint-fixtures
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask lint-fixtures`
...
ok src/mode_flags.rs: clippy::fn_params_excessive_bools
FAILED src/mutex.rs
ok src/namespace_mirror.rs: clippy::module_inception
...
  src/mutex.rs: the fixture expects no lint
  src/mutex.rs: Clippy reported clippy::disallowed_types, which the fixture doesn't expect
2 lint fixture findings
$ echo "exit $?"
exit 1
```

To add a lint to the policy:

1. Turn the lint on in the `[workspace.lints]` table of [Cargo.toml](../Cargo.toml), or ban the type or method in [clippy.toml](../clippy.toml).
2. Add a fixture file under [tests/lint-fixtures/src](../tests/lint-fixtures/src) with code that triggers the lint, and declare its module in [src/lib.rs](../tests/lint-fixtures/src/lib.rs).
3. Name the lint on an `// expect-lint:` line in the new file.
4. Run `cargo xtask lint-fixtures`. The task prints an `ok` line for the new file and exits with status 0. If you delete the `// expect-lint:` line, the task marks the file `FAILED` and exits with status 1, as in the run above.

## cargo xtask portal-assets

This task builds the static [portal](portal.md) into `portal/dist`. It runs the portal's `build.mjs` with Node.js, so install the portal's packages first, as the [portal README](../portal/README.md#build-and-open-the-portal) describes. When the build fails, the task prints `portal asset build failed:` and the build's exit status, and exits with status 1.

The [portal asset tests](../xtask/tests/portal_assets.rs) check both failure paths without installing Node.js. The failed-build test hard-links the built task runner as `node`, which rejects `build.mjs`. No test opens that executable for writing while tests launch commands in parallel.

When `node` isn't on the `PATH`, the task can't start the build:

```console
$ command -v node
$ echo "exit $?"
exit 1
$ cargo xtask portal-assets
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.02s
     Running `target/debug/xtask portal-assets`
could not start node; check that Node.js is on PATH: No such file or directory (os error 2)
$ echo "exit $?"
exit 1
```

## cargo xtask run

This task gives a check its own [hermetic run](hermetic-runs.md): a run ID, and containers, networks, volumes, image tags, and scratch directories that belong to that run alone. Without an operation, it prints its usage and exits with status 1:

```console
$ cargo xtask run
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask run`
Usage: cargo xtask run --runtime podman <operation>
  start                              Print a new run ID
  create ID directory|network|volume ROLE
                                     Create and print a run-created name
  reserve ID container|image ROLE    Record and print a name before create or build
  publish ID ROLE PORT IMAGE [-- COMMAND ...]
                                     Start a container on its own internal network
                                     and print its loopback TCP port
  cleanup ID                         Remove only resources the run created
$ echo "exit $?"
exit 1
```

Every operation needs `--runtime podman`. Azure Double uses Podman as its container runtime, and the task rejects any other runtime before the run changes.

`start` prints a new run ID, `create` makes a resource for a role and prints its name, and `cleanup` removes only the resources the run created. This run creates one directory. A role uses lowercase letters, digits, and interior hyphens, so `create` rejects `Client` and exits with status 1. After cleanup, the run's manifest stays:

```console
$ run=$(cargo xtask run start --runtime podman)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask run start --runtime podman`
$ echo "exit $?"
exit 0
$ echo "$run"
037c3efbeab2bdc9-fa11b3e3878b9f4a
$ echo "exit $?"
exit 0
$ cargo xtask run create "$run" directory client --runtime podman
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask run create 037c3efbeab2bdc9-fa11b3e3878b9f4a directory client --runtime podman`
double-037c3efbeab2bdc9-fa11b3e3878b9f4a-client
$ echo "exit $?"
exit 0
$ ls target/hermetic/"$run"
double-037c3efbeab2bdc9-fa11b3e3878b9f4a-client
manifest
$ echo "exit $?"
exit 0
$ cargo xtask run create "$run" directory Client --runtime podman
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask run create 037c3efbeab2bdc9-fa11b3e3878b9f4a directory Client --runtime podman`
use 1 to 32 lowercase letters or digits, with optional interior hyphens
$ echo "exit $?"
exit 1
$ cargo xtask run cleanup "$run" --runtime podman
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask run cleanup 037c3efbeab2bdc9-fa11b3e3878b9f4a --runtime podman`
$ echo "exit $?"
exit 0
$ ls target/hermetic/"$run"
manifest
$ echo "exit $?"
exit 0
```

The [hermetic runs page](hermetic-runs.md) describes the Podman resources, published ports, which commands can run at the same time, how cleanup recovers after an interruption, and the tests.
