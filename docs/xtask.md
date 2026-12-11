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
  lint-fixtures  Check that Clippy reports exactly the expected lints for each
                 fixture in tests/lint-fixtures
$ echo "exit $?"
exit 1
```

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
