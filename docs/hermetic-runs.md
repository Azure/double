# Hermetic runs

A check that starts containers, networks, or scratch directories must not touch anything another check created or another person owns. `cargo xtask run` gives each check a hermetic run: a run ID, names that include that ID, and a manifest in `target/hermetic/<run>/manifest/` that records each resource before the run makes it. Cleanup reads the manifest and removes only what the run recorded and labeled, so two runs in one workspace never remove each other's resources. The code is in [xtask/src/run.rs](../xtask/src/run.rs) and the [xtask/src/run](../xtask/src/run) folder, and the [development tasks page](xtask.md#cargo-xtask-run) shows the task's usage.

## Start a run and create resources
Start a run from the worktree that contains the check's code. Even two runs in the same workspace get separate IDs, names, and manifests. Azure Double uses Podman as its container runtime. Pass `--runtime podman` once per command, before any `--`; any other runtime, including `docker`, is rejected before the run changes. Use the same workspace and runtime for cleanup.

A `run` argument that is not valid UTF-8 produces an error on standard error and exit status 1.

```sh
run=$(cargo xtask run start --runtime podman)
network=$(cargo xtask run create "$run" network services --runtime podman)
volume=$(cargo xtask run create "$run" volume data --runtime podman)
scratch=$(cargo xtask run create "$run" directory client --runtime podman)
```

`create` makes the resource and prints its name. A directory is `target/hermetic/<run>/double-<run>-<role>`. A network or volume is named `double-<run>-<role>` and carries the label `org.azure.double.run=<run>`. Every network the run creates is internal, so its containers can't connect to addresses outside it.

A role is 1 to 32 characters long, uses only lowercase ASCII letters, digits, and hyphens, and starts and ends with a letter or digit. Any other role is rejected before the run changes. Each role names one resource of each kind per run.

Use `reserve` before a Podman command that creates a container or builds an image. It prints a run-scoped container name or local image tag. Pass that exact result to Podman and apply `--label "org.azure.double.run=$run"` when creating the container or building the image. For example:

```sh
name=$(cargo xtask run reserve "$run" container client --runtime podman)
tag=$(cargo xtask run reserve "$run" image client --runtime podman)
```

Only reserve tags for images the run builds. Use a digest for a base image, and never reserve a base image. Cleanup removes only the reserved tag, so the base image stays.

## Run commands at the same time

- Commands for different runs can run at the same time.
- In one run, `create`, `reserve`, and `publish` commands with different roles can run at the same time, and the manifest records every resource they make.
- If two commands in one run record the same kind and role, one of them exits with status 1 and the message `resource already recorded`.
- Run `cleanup` after every other command for the run has finished.

## Publish a TCP port

`publish` gives a host client access to a listener in a container. It creates an internal network named like the container, then starts a named, labeled container on that network from a local image. It never pulls the image. It asks Podman to bind an available IPv4 loopback port, reads back the binding, records the container port, host port, and address in the container's manifest entry, and prints the host port. Use the printed number rather than choosing a host port in advance.

```sh
image=mcr.microsoft.com/azurelinux/base/python:3.12@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
podman pull "$image"
host_port=$(cargo xtask run --runtime podman publish "$run" listener 8080 "$image" -- python3 -m http.server 8080)
curl --silent --show-error --retry 10 --retry-all-errors --retry-delay 1 "http://127.0.0.1:$host_port/"
```

The `publish` command prints only the host port, which the script keeps in `host_port`. `curl` then gets the directory listing that the server in the container returns. In this run, the commands print the port and the first lines of the listing. While the server starts, `curl` can report a reset connection before a retry succeeds:

```console
$ echo "$host_port"
42625
$ curl --silent --show-error --retry 10 --retry-all-errors --retry-delay 1 "http://127.0.0.1:$host_port/" | head -n 5
curl: (56) Recv failure: Connection reset by peer
<!DOCTYPE HTML>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Directory listing for /</title>
$ echo "exit $?"
exit 0
```

Arguments after `--` replace the image's default command and reach it unchanged, including arguments such as `--runtime`. The container can reach other containers on its network, and the host can reach it through the published port. It can't connect to any address outside its network.

The container is recorded before it starts, so cleanup can still remove it if the process stops before the port reaches the manifest.

Podman chooses the host port when it creates the container and binds it when the container starts, so another local socket can take the port in between. When the start fails because the address is in use, `publish` removes that container and starts a new one, which gets a new port. It makes at most three starts and reports any other start error at once.

## Recover after interruption

`create` and `publish` record each resource as `pending` in the run's manifest, make the resource, and then mark it `created`. `publish` records the port at the same time. `reserve` records a name as `pending`, and it stays `pending` because Podman makes the resource outside `cargo xtask run`.

Each change to the manifest writes the next numbered file in `target/hermetic/<run>/manifest/`, and the file with the highest number is the current manifest. When two commands try to write the same number, the second one reloads the newer manifest and applies its change again, so no change is lost.

To recover, keep the run ID, which is also the name of the run directory, and run:

```sh
cargo xtask run cleanup "$run" --runtime podman
```

Cleanup removes recorded containers first, then the other recorded resources, newest first.

- **Podman resources:** Cleanup removes a recorded container, image tag, network, or volume in either state when it carries the run's label. A missing resource needs no action. If a recorded name exists without the run's label, cleanup stops with status 1 and the message `ownership label mismatch`, and leaves that resource in place.
- **Directories:** Cleanup removes `created` directories and their contents. It leaves `pending` directories in place, because `create` failed or stopped before it could confirm that it made them. Another process may own a directory with that name, so check a pending directory before you remove it yourself.

Cleanup leaves the manifest and unrecorded resources in place. On an inspection, label, or removal error, cleanup exits with status 1. Resolve the cause and run the same command again. Don't broaden cleanup to other resources.

## Test hermetic runs

The default `hermetic` tests in [xtask/tests/hermetic.rs](../xtask/tests/hermetic.rs) need no container runtime. They use a Podman stand-in where a test needs one:

```console
$ cargo test --locked -p xtask --test hermetic
   Compiling xtask v0.1.0 (/tmp/work/xtask)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.62s
     Running tests/hermetic.rs (target/debug/build/xtask/d2c321372764d9b9/out/hermetic-d2c321372764d9b9)

running 14 tests
test docker_runtime_is_rejected_with_the_supported_runtime ... ok
test workspace_identity_uses_fnv1a ... ok
test create_does_not_claim_an_existing_dangling_symlink ... ok
test runtime_position_is_independent_of_operation ... ok
test failed_create_leaves_a_directory_another_process_made ... ok
test non_utf8_run_argument_reports_an_error ... ok
test engine_launch_error_names_runtime ... ok
test absence_uses_status_not_diagnostic_text ... ok
test concurrent_runs_have_disjoint_names_and_manifests ... ok
test directory_cleanup_resumes_after_partial_removal ... ok
test concurrent_creates_in_one_run_are_all_recorded_and_removed ... ok
test publish_starts_again_when_another_socket_takes_the_chosen_port ... ok
test publish_does_not_start_again_after_other_start_errors ... ok
test invalid_runtime_or_resource_cannot_change_a_run ... ok

test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s

$ echo "exit $?"
exit 0
```

### Check cleanup scope with Podman

The `hermetic_engine` integration target requires the `engine` feature. Default workspace tests skip it; Clippy checks it with `--all-targets --all-features`. Set `DOUBLE_TEST_RUNTIME=podman` and set `DOUBLE_TEST_IMAGE` to a local digest reference for a Linux image that contains `sh`, `sleep`, and `python3`, such as the image in the publish example. Pull the image first; the lane never pulls. Then run:

```sh
cargo test --locked -p xtask --features engine --test hermetic_engine
```

The lane fails when the runtime is unset or unavailable, or can't use the image. It checks that:

- Cleanup removes recorded networks and volumes, and leaves an unrecorded network with the same label unchanged.
- Cleanup leaves a recorded container name that lacks the run's label in place and exits with status 1.
- The manifest records each published port, and the port matches Podman's live loopback binding.
- A host client gets a response from a published listener, and the listener's container can't connect to an address outside its network.
- Arguments after `--` reach the container unchanged.
- Cleanup removes two recorded image tags, one built from the other, and keeps their base image.
- Cleanup removes a container before the network and volume it uses.
- A `publish` that fails leaves the container recorded as `pending`, and cleanup still succeeds.

The default `hermetic` tests use a Podman stand-in to check that `publish` starts again only after the port-in-use error, because the real engine can't be made to lose that race on demand.

Each test removes what it made and checks every removal. If a removal fails, the test fails and keeps the run directory for recovery.

### Check concurrent runs with Podman

The following check needs no image. It creates networks and volumes for two runs concurrently. It removes one recorded network as if cleanup stopped there, then checks that retrying leaves both the peer's resources and an unrecorded volume with the same prefix and label intact. The `teardown` function runs every removal step even when an earlier step fails, and the script exits with status 1 if any step failed.

```sh
set -eu
run() { cargo xtask run "$@" --runtime podman; }
a=$(run start)
b=$(run start)
sentinel="double-$a-sentinel"
podman volume create --label "org.azure.double.run=$a" "$sentinel"
teardown() {
  status=$?
  run cleanup "$a" || status=1
  run cleanup "$b" || status=1
  podman volume rm "$sentinel" || status=1
  exit "$status"
}
trap teardown EXIT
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

## Isolated workspace checks

Run the standard CI suite inside an isolated acceptance container:

```sh
cargo xtask ci --runtime podman
```

The command checks the current `HEAD` commit; commit the desired changes before running it. It provisions the pinned image and dependencies first, then runs the ordinary `cargo xtask ci` check list in a container with no network and no host mounts. Provisioning may need network access to obtain the image, toolchain, crates, and advisory data. A failed check preserves its exit status; a cleanup error also makes an otherwise successful run fail.

To fetch crates from a registry mirror instead of crates.io, set `DOUBLE_CARGO_CONFIG` to the path of a Cargo configuration file on the host. Provisioning copies that file into its container as the `dev` user's Cargo configuration after it installs the system packages and before it installs the Rust toolchain and fetches the crates. After the fetch, provisioning deletes the file and links the fetched registry index, cache, and source directories under the crates.io registry name, so the checks can resolve the locked crates without network access. The acceptance container starts from that provisioned image and doesn't have the file.

A test that checks the run's containers, exit status, and cleanup sets [`DOUBLE_TEST_CI_STEPS`](xtask.md#cargo-xtask-ci) to the steps it needs. The command checks the names before it starts the run and passes them to the acceptance container as `cargo xtask ci --steps`. Plain `cargo xtask ci` ignores the variable. The tests of a failed check and a failed cleanup run only `fmt`. The `single_runtime_acceptance` test unsets the variable and runs the whole suite, and the `quick_runtime_acceptance` test runs only `fmt`. The acceptance run job runs the first on a push to `main` and the second on a pull request.

Cargo runs one compiler job at a time in the acceptance container, which uses the least memory. No memory threshold is measured. To run more jobs at once on a host with memory to spare, set `DOUBLE_CI_BUILD_JOBS`. The CI workflow sets it to 4 for a job that runs one check and to 2 for the job that runs two at once, on runners with 16 GB of memory.

The command prints the run ID first, then the provisioning output, an inspection line for the acceptance container that ends with its network mode, `none`, and the output of each check. With `DOUBLE_TEST_CI_STEPS` unset, the run checks the whole suite, and when every check passes, the last check line is `all 13 steps passed`. The output below comes from a run without the `content` and `coverage` steps, and from a suite whose `test` step also ran the factory's tests, so it lists 10 steps and no `factory-test`, `content` or `coverage` line. It comes from a run with `RUSTDOC=/bin/false` set in the acceptance container, so the `test` and `doc` checks fail. The command then exits with status 1, and cleanup leaves no container, image, network, or volume with the run's label. The output is shortened after the run ID and inside the `test`, `lint-fixtures` and `lint-map` output:

```console
Run ID: e985723df5e4c636-1e78cdd763af283f
...
Run inspection: 6f7f65354f352eee77dac569fbb228582348f6415254f6cc23f5075ce53e021e double-e985723df5e4c636-1e78cdd763af283f-accept 2026-12-15 10:06:28.963658942 +0000 UTC e985723df5e4c636-1e78cdd763af283f none
==> fmt: cargo fmt --all -- --check
ok fmt
==> build: cargo build --workspace --locked
ok build
==> test: cargo test --workspace --locked
...
FAILED test: exit status: 1
==> clippy: cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
ok clippy
==> doc: cargo doc --workspace --no-deps --locked
FAILED doc: exit status: 101
==> lint-fixtures: cargo xtask lint-fixtures
...
ok lint-fixtures
==> lint-map: cargo xtask lint-map
...
ok lint-map
==> deny: cargo xtask deny
advisories ok, bans ok, licenses ok, sources ok
Advisory database commit: e38d1f9528843c0beafa140dfd9f646e74728dec
ok deny
==> portal-assets: cargo xtask portal-assets --check
ok portal-assets
==> notices: cargo xtask notices --check
THIRD-PARTY-NOTICES.txt and portal/dist/notices.txt are current: 29 Rust crates listed.
ok notices
2 of 10 steps failed: test, doc
```

### Input cache

An input cache lets provisioning install the locked crates, the portal's npm packages, and the system packages without a registry, and lets the acceptance check's build image install cargo-deny and the advisory database too. Fill it on a machine with network access:

```sh
cargo xtask input-cache "$HOME/.cache/double-inputs"
```

The task downloads each crate in `Cargo.lock` with `cargo fetch`, each package in `portal/package-lock.json` that installs on Linux on the machine's architecture with `npm pack`, and the system packages from the pinned image's own repositories in a container of that image, as `tdnf install` resolves them there. It downloads the cargo-deny release archives that [`xtask/ci/prepare.sh`](../xtask/ci/prepare.sh) pins, for x86_64 and aarch64, from GitHub, and clones the newest commit of the [RustSec advisory database](https://github.com/rustsec/advisory-db) with Git. Cargo and npm use the account's own settings, so a `[source.crates-io] replace-with` entry in `~/.cargo/config.toml`, or a `registry` in `~/.npmrc`, makes every crate or npm package download come from that source, and the task asks no other registry for them. The `deny` part downloads the cargo-deny archives from GitHub whatever those settings are, and the advisory database with the account's Git settings, so on a machine that reaches only a mirror, name `crates npm system`. It stores each crate and npm package under `<algorithm>/<hex digest>` after it checks the digest that the lockfile records. It stores each cargo-deny archive under `sha256/<hex digest>` after it checks the digest that `prepare.sh` pins, and downloads an archive again when the cached copy doesn't match that digest. It stores the advisory database, packed with its Git folder, under `sha256/<hex digest>`, and writes that digest to the file `advisory-db`. It stores each system package under `sha256/<hex digest>` and lists the system packages under `system/`, keyed by the image, the machine, and the package list. The key reads the image from the first line of [`xtask/ci/azure-linux-image`](../xtask/ci/azure-linux-image) without a final CR or surrounding blanks, so a checkout with CRLF line endings fills the list that a run from the committed pin looks for. Name the kinds to fill only some: `crates`, `deny`, `npm`, or `system`. When the configured source can't supply a locked package, for example because a mirror doesn't have a new release or refuses the package, the task fails and names it.

To use the cache, set `DOUBLE_INPUT_CACHE` to the directory's full path on the engine's host:

```sh
DOUBLE_INPUT_CACHE="$HOME/.cache/double-inputs" cargo xtask ci --runtime podman
```

Provisioning mounts the directory read-only at `/input-cache`, and [`xtask/ci/provision.sh`](../xtask/ci/provision.sh) checks every cached file before it uses it:

- **System packages.** Each package must carry a valid signature from a key that the pinned image keeps in `/etc/pki/rpm-gpg`, where its repository settings find their keys. Provisioning then installs the packages with every package repository off, and checks that an installed package provides each listed system package.
- **Crates.** Each crate archive's SHA-256 must equal its `checksum` in `Cargo.lock`, and provisioning checks every archive before it unpacks any. It unpacks the crates into a Cargo directory source that replaces crates.io, and records the SHA-256 of each unpacked file in the crate's `.cargo-checksum.json`, as `cargo vendor` does. Cargo then refuses a crate whose files changed after unpacking.
- **npm packages.** Each tarball's digest must equal its `integrity` in `portal/package-lock.json`. Provisioning points each package at its checked tarball before `npm ci` runs offline.
- **cargo-deny and the advisory database.** Only the acceptance check's build image installs them from the cache. The cargo-deny archive's SHA-256 must equal its pin in `prepare.sh`, and the advisory database archive's must equal the digest that the cache's `advisory-db` file records. cargo-deny refuses a database older than 90 days, so fill the `deny` part again within that time.

When the cache lacks a package, or a cached file fails its check, provisioning fails and names the package, for example `The input cache lacks crate serde 1.0.228.` When the cache has no list of system packages for the run's key, the message names that key and the keys the cache holds. The system packages include the remote Podman client, so the `engine-client` step also installs from the cache with every repository off; a cache filled without that client needs its `system` part filled again. The isolated run's provisioning downloads the toolchain, cargo-deny, and the advisory database. The acceptance container doesn't mount the cache, and keeps no network. `DOUBLE_INPUT_CACHE` replaces `DOUBLE_CARGO_CONFIG`, so a run refuses both. CI runs don't set either variable and download from the public registries, except the acceptance build image job, which fills a cache from them first, because the acceptance check's `--build-image` mode needs a configured crate source. The `input cache` CI job runs the [`input_cache_engine`](../xtask/tests/input_cache_engine.rs) test, which fills a cache with Node.js's system packages and an npm package. It installs them from the cache in a container with no network, and checks that a changed system package is refused. It also commits a container that had a cache mounted, and checks that the image has no cache.

Before the acceptance check's build image runs its `rustc` probe or any provisioning step, it checks the cache on the engine's host for the system package list under the commit's key, each package that list names (including the remote Podman client), and an archive for each crate with a checksum in the committed `Cargo.lock`. The toolchain container runs with no network and mounts only the cache, read-only. It receives the committed provisioning scripts, image pin, and crate inventory on standard input, so a long lock file does not lengthen the command. It computes the system key on the engine's host and reports gaps by cache section with the corresponding `cargo xtask input-cache` command. Missing inputs stop the check with exit 6. This is a presence check: provisioning still verifies checksums and signatures and checks npm packages, cargo-deny, and the advisory database.

Provisioning reads `/input-cache` as an input cache when the folder is a mount or holds files. `podman commit` keeps the mount point in the build image as an empty folder, so a provisioning step inside that image has no cache.

## Concurrent engine-host check

The concurrent test runs two isolated workspace checks against the same commit and verifies that their containers overlap without sharing run-owned names, ports, or manifests. It also checks that sentinel resources and selected host configuration remain unchanged.

Run this test on x86-64 Linux with the pinned Rust toolchain, Podman, Git, and GNU `timeout`. Provisioning installs an x86-64 Rust toolchain in the run's container, so an arm64 host can't run it. The pinned image from [`xtask/ci/azure-linux-image`](../xtask/ci/azure-linux-image) must be present locally; if it is absent, pull that image before running the test. Both checks and the sentinel run at once. The CI runtime job runs this test on a [GitHub-hosted](https://docs.github.com/en/actions/reference/runners/github-hosted-runners#standard-github-hosted-runners-for-public-repositories) `ubuntu-24.04` runner, which has 16 GB of memory in a public repository. The memory a local run needs isn't measured. If it fails on a smaller host, use the CI runtime job.

```sh
export DOUBLE_TEST_RUNTIME=podman
export DOUBLE_TEST_IMAGE="$(cat xtask/ci/azure-linux-image)"
podman image exists "$DOUBLE_TEST_IMAGE" || podman pull "$DOUBLE_TEST_IMAGE"
cargo test --locked -p xtask --features engine --test ci_concurrent -- --nocapture
```

The test starts two detached worktrees from the current `HEAD`, runs both acceptance checks through Podman, and reports their manifests and observed resources. Each check runs only the `fmt` and `doc` steps, because the test checks that the runs stay apart, and the `doc` step runs long enough for both containers to overlap. Both checks inherit `DOUBLE_INPUT_CACHE`, so a host with an [input cache](#input-cache) provisions both from it.

Each side runs with a Podman stand-in first on `PATH`. The test compiles it from [`concurrent_engine.rs`](../xtask/tests/support/concurrent_engine.rs). The stand-in records each container the side inspects. It pauses the command that starts the acceptance container until both runs are ready to start theirs. Then it runs Podman with the same arguments. The [`concurrent_check`](../xtask/tests/concurrent_check.rs) test checks the stand-in and how the test reads logs, manifests, and host files, with no engine. Its process-group check sends `TERM` only after the descendant reports readiness over a private socket. The descendant answers after the timeout monitor exits, and the socket reaches EOF when group cleanup returns. The engine-free tests run in [`cargo xtask ci`](xtask.md#cargo-xtask-ci).

The test counts the overlap only when Podman shows each side's own acceptance container running at the same time as the other's. Each container must have the name in its side's ready record and its side's run label, and its side's manifest must record it. The two sides' runs must differ. Podman reads the two containers one after the other, so the test inspects them twice. The overlap counts when both inspections show the same two container runs, with the same IDs and start times. If the first container has the same ID and start time in both inspections, it was running when Podman inspected the second container.

Each side runs under `timeout`, in its own process group. After 35 minutes, the group gets `TERM`. If the side still runs a minute later, the group gets `KILL`. When the side exits, the test kills what remains of its group, such as a process that ignored `TERM`, and waits for the group to empty. Until then, it doesn't reap the side's `timeout` process, which leads the group, so the group's ID can't pass to another process. The test stops both sides before it cleans up either. Each engine, Git, and cleanup command that the observer runs also runs under `timeout`: it gets `TERM` after 10 minutes, and `KILL` 30 seconds later.

When the test ends, it prints each stopped side's log, removes both worktrees, and cleans up the observer run. Git removes a worktree it lists. A side directory that Git doesn't list, which an interrupted `git worktree add` can leave, is deleted. If it can't stop a side, that side's log stays beside the kept worktree, as `<side>.log` in the evidence directory. When the test fails, it also cleans up each side's run from the side's worktree. Each run the side started has a directory with a manifest under the worktree's `target/hermetic`, and the run's directory and manifest exist before it creates any engine resource. The test cleans up the worktree's only run, which the side's log, when it names a run, must name too. A worktree with no run directory started no run, so nothing of it needs cleaning up.

The test keeps a side's worktree and the observer run when the side's cleanup fails, when the worktree's runs can't be listed, when the worktree holds several runs, when its log names a run that the worktree doesn't hold, when a side's processes can't be stopped, or when the worktree can't be removed. It prints the reason, the worktree's path, and the observer run's ID. To finish the cleanup:

1. Confirm that the side's processes have stopped. The test waits up to 10 seconds for a side's process group to empty after it kills the group. If processes remain, stop here and keep the worktree and the observer run.
2. Look for the side's run under the worktree's `target/hermetic` directory. If you can't list its runs or tell which one is the side's, stop here and keep the worktree and the observer run. If you identified a run, clean it up from the kept worktree with `cargo xtask run cleanup <run> --runtime podman`. If the directory holds no run, skip this step.
3. From the original checkout, run `git worktree list`. If it doesn't list the worktree, delete the directory. If it lists the worktree, run `git worktree remove --force <worktree>`.
4. If that fails because an interrupted add left the worktree without a `.git` file, restore that file for this worktree only. Under `$(git rev-parse --git-common-dir)/worktrees`, find the entry whose `gitdir` file holds `<worktree>/.git`. Write `gitdir: <entry>` to `<worktree>/.git`, with the entry's absolute path, and run `git worktree remove --force <worktree>` again. Don't run `git worktree prune`, which also removes other worktrees' stale records.
5. Run `git worktree list` again and confirm that it no longer lists the worktree.
6. Clean up the observer run last, with `cargo xtask run cleanup <observer> --runtime podman` from the original checkout.
