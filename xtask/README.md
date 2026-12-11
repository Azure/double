# Hermetic run resources

Use `cargo xtask run` from the worktree that owns the check. A run ID combines a hash of the canonical worktree path with a fresh random value. Even two checks in the same worktree get different names. Pass `--runtime podman` or `--runtime docker` as the last option on every operation; cleanup requires the original runtime and worktree.

```sh
run=$(cargo xtask run start --runtime podman)
network=$(cargo xtask run create "$run" network services --runtime podman)
volume=$(cargo xtask run create "$run" volume data --runtime podman)
scratch=$(cargo xtask run create "$run" directory client --runtime podman)
```

`start` prints the ID; `create` prints the engine name or directory basename. The directory is under `target/hermetic/<run>/`. A role contains 1–32 lowercase ASCII letters or digits, with hyphens allowed between them. Use one owner per run and issue its operations sequentially. Start a separate run for parallel work.

Use `reserve` before an engine command that creates a container or builds an image. It prints a run-scoped container name or local image tag. Pass that exact result to the engine and apply `--label "org.azure.double.run=$run"` when creating the container or building the image. For example:

```sh
name=$(cargo xtask run reserve "$run" container client --runtime podman)
tag=$(cargo xtask run reserve "$run" image client --runtime podman)
```

Only reserve tags for images the run builds. Use a digest for a base image; never register a base image for cleanup.

## Recover after interruption

Each allocation replaces `target/hermetic/<run>/manifest.json` before creating the resource. The manifest records the ID, runtime, and each resource's kind, role, and exact name. A recorded reservation can be absent if creation stops. Keep the ID (also the name of the run directory) and execute:

```sh
cargo xtask run cleanup "$run" --runtime podman
```

Cleanup validates the manifest before removal. It removes recorded containers first, then other recorded resources, including the contents of recorded scratch directories. Engine resources must carry the matching ownership label. A missing resource needs no action. On an inspection, label, or removal error, cleanup exits unsuccessfully and retains the manifest. Resolve the cause and retry the same command; do not broaden cleanup to other resources. The manifest remains available for inspection after success.

## Check cleanup scope with Podman

The following check needs no image. It creates networks and volumes for two runs concurrently. It removes one recorded network as if cleanup stopped there, then checks that retrying leaves both the peer's resources and an unrecorded volume with the same prefix and label intact.

```sh
set -eu
run() { cargo xtask run "$@" --runtime podman; }
a=$(run start)
b=$(run start)
sentinel="double-$a-sentinel"
podman volume create --label "org.azure.double.run=$a" "$sentinel"
trap 'run cleanup "$a"; run cleanup "$b"; podman volume rm "$sentinel"' EXIT
pair() { run create "$1" network services && run create "$1" volume data; }
pair "$a" & first=$!
pair "$b" & second=$!
wait "$first"
wait "$second"
before=$(podman volume inspect "$sentinel")
peer=$(podman network inspect "double-$b-services")
podman network rm "double-$a-services"
run cleanup "$a"
run cleanup "$a"
test "$(podman volume inspect "$sentinel")" = "$before"
test "$(podman network inspect "double-$b-services")" = "$peer"
podman volume exists "double-$b-data"
if podman volume exists "double-$a-data"; then exit 1; else test "$?" -eq 1; fi
```
