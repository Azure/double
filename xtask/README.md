# Run-owned directories

Start a run in the workspace that owns the check. Even two runs in the same workspace get separate IDs, directories, and manifests. Azure Double uses Podman as its container runtime. Pass `--runtime podman` once per command; any other runtime, including `docker`, is rejected before the run changes. Use the same workspace and runtime for cleanup.

A `run` argument that is not valid UTF-8 produces an error on standard error and exit status 1.

```sh
run=$(cargo xtask run start --runtime podman)
name=$(cargo xtask run create "$run" directory client --runtime podman)
test -d "target/hermetic/$run/$name"
cargo xtask run cleanup "$run" --runtime podman
```

`create` makes the directory `target/hermetic/<run>/double-<run>-<role>` and prints its name. A role is 1 to 32 characters long, uses only lowercase ASCII letters, digits, and hyphens, and starts and ends with a letter or digit. `create` rejects any other role before the run changes. Each role names one directory per run.

## Run commands at the same time

- Commands for different runs can run at the same time.
- In one run, `create` commands with different roles can run at the same time, and the manifest records every directory they create.
- If two `create` commands in one run use the same role, one of them exits with status 1 and the message `resource already recorded`.
- Run `cleanup` after every `create` for the run has finished.

## Recover after interruption

`create` records the directory as `pending` in the run's manifest, creates the directory, and then marks it `created`. Each change to the manifest writes the next numbered file in `target/hermetic/<run>/manifest/`, and the file with the highest number is the current manifest. When two commands try to write the same number, the second one reloads the newer manifest and applies its change again, so no change is lost.

Cleanup removes `created` directories and their contents. It leaves `pending` directories in place, because `create` failed or stopped before it could confirm that it made them. Another process may own a directory with that name, so check a pending directory before you remove it yourself. Cleanup also leaves the manifest and unrecorded directories in place. If cleanup stops, run it again with the same ID.
