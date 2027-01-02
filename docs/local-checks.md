# Run the checks locally

`cargo xtask ci` runs the standard CI suite, as the [contribution guide](../CONTRIBUTING.md#build-and-check-the-rust-workspace) describes. This page covers the tests that need a program outside the Rust toolchain, some of which the suite compiles for Clippy but doesn't run. It also covers how the factory prompt-check tests run, and the pre-commit hook. The [dependency policy](dependency-policy.md#run-the-check) covers `cargo xtask deny`, and [Development tasks](xtask.md) covers every other task.

## Verify the Verus proofs

[Verus](https://github.com/verus-lang/verus) proves each function that the [tool pins](../xtask/ci/verus.toml) list in the Rust code Azure Double runs: the [state store's precondition decision](#state-store-proof), the [Microsoft Graph page range](#graph-page-range-proof), and [Resource Manager API version selection](#arm-api-version-selection-proof). Each proof has its own manifest and lockfile outside the main workspace. The Verus standard library, `vstd`, needs `synstructure` 0.13 through its macros. The main workspace needs 0.14. Separate Cargo workspaces let both pass the same [dependency policy](dependency-policy.md) without allowing a duplicate version. The product build neither downloads nor links `vstd`.

### Run the proofs

**Prepare with network access.** Run these blocks in one Bash session at the repository root on an x86-64 Linux host with Podman. Stop on any error and follow the cleanup step below. Build the [dev image](dev-container.md) with the guide's `podman build` command. Give it a tag unique to this run and set `image` to that tag. The image needs `unzip`. If it's missing, add it to the `tdnf install` command in a disposable copy of the [Containerfile](../.devcontainer/Containerfile) and rebuild the image.

The first container clones the commit at `HEAD`, without uncommitted edits. A Git bundle carries the commit even from a linked worktree. Give the two volumes unique names so they survive `--rm` and stay separate from other runs. One holds the checkout. The other holds the `dev` account's home, including the proof manifests' cached crates, the advisory database, Verus and its [Z3 solver](https://github.com/Z3Prover/z3). The [`verus_tools` helper](../xtask/ci/prepare.sh) reads the [verifier pins](../xtask/ci/verus.toml), checks the archive before extraction, lists the proof manifests with `cargo xtask verus --list-manifests` and fetches each proof's dependencies as in the [CI job](continuous-integration.md#verus-proofs).

```bash
set -o pipefail
run=double-verus-$(cat /proc/sys/kernel/random/uuid)
podman volume create "$run-workspace"
podman volume create "$run-home"
set -- --pull=never --volume "$run-workspace:/workspaces/double" --volume "$run-home:/home/dev" --workdir /workspaces/double
git bundle create - HEAD | podman run --rm -i "$@" "$image" bash -euc '
  cat > /tmp/double.bundle
  git clone --quiet /tmp/double.bundle .
  git rev-parse HEAD
  source xtask/ci/prepare.sh
  retry cargo fetch --locked
  retry cargo deny fetch db
  verus_tools
'
```

**Check offline.** After preparation exits with status 0, Podman removes the first container. From the same host shell, start a new container with `podman run --network none`. `"$@"` reuses the two volumes and working directory. Set `VERUS_Z3_PATH` to the full path of the bundled solver. The task runs `verus` and `cargo-verus` from the same directory and checks the [workspace Rust toolchain](../rust-toolchain.toml).

```bash
podman run --rm --network none --env CARGO_NET_OFFLINE=true "$@" "$image" bash -euc '
  git rev-parse HEAD
  export VERUS_Z3_PATH="$HOME/verus-x86-linux/z3"
  cargo xtask verus
'
```

Check that both containers print the same commit. On success the second container reports passing dependency checks, prints the [proof summary](xtask.md#cargo-xtask-verus) with one entry for each root and exits with status 0. If the dependency check fails, follow [Fix a failing check](dependency-policy.md#fix-a-failing-check) for the proof manifest it names. If a tool version differs, repeat the preparation with the pinned release.

[`--fwd-verus-args-to roots`](https://github.com/verus-lang/verus/blob/c2ee7483d80a0141c54b29955b53c1b4f8774bf6/source/docs/guide/src/cargo_verus.md) applies [`--no-cheating`](https://github.com/verus-lang/verus/blob/c2ee7483d80a0141c54b29955b53c1b4f8774bf6/source/docs/guide/src/tcb.md#no-cheating-mode) to each proof package. Verus rejects that flag when building `vstd` itself. The proof relies on the verifier, the solver and the library's specifications of Rust operations.

**Test the checker.** Repeat the offline block with `cargo test --locked --offline -p xtask --features verus-tests --test verus_inputs --test verus` in place of `cargo xtask verus`. The tests run the built task in disposable copies of the local commit. The default suite includes `verus_inputs`, which checks the proof list, the opt-ins and the library paths without Verus. The `verus` target requires the `verus-tests` feature and the pinned tools. The repository's proofs and a sample proof must pass. The checker must reject an `admit()` that skips an obligation, a reversed version comparison, a result that covers the generated methods alone, a Graph page that offers a continuation after an exact final page, a first-value-wins API version selection, and a false postcondition in one proof package. With a stand-in for the verifier, it must also reject a missing or duplicate result for one listed function, or a result in the wrong root, while the other roots pass.

After the check, even if it fails, remove only this run's volumes and image tag from the host shell:

```bash
podman volume rm "$run-workspace" "$run-home"
podman image rm "$image"
```

### State store proof

The [proof manifest](../crates/azure-double-state/verus/Cargo.toml) builds the store's `src/lib.rs` and has its own [lockfile](../crates/azure-double-state/verus/Cargo.lock). Its default `verus` feature enables only attributes on the input and error types and on `Precondition::check`. The [store build](../crates/azure-double-state/build.rs) tells Rust to recognize that feature name without enabling it. The [precondition proof](design/state-store.md#precondition-proof) describes what it covers.

One offline run of this proof alone on six virtual CPUs takes 136.661 seconds with a fresh target, including dependencies. Verus reports 1,001 milliseconds for the proof package and 2,919 microseconds of solver time for `Precondition::check`. Of the 15 verified functions, 14 are generated methods. These are verification costs, not request timings.

### Graph page range proof

The [Graph proof manifest](../crates/azure-double/verus/Cargo.toml) builds [src/graph/range.rs](../crates/azure-double/src/graph/range.rs) of the `azure-double` binary as its library and has its own [lockfile](../crates/azure-double/verus/Cargo.lock). The [Graph routes page](services/graph/routes.md#routes-and-queries) describes what the proof covers and what it assumes.

The same `cargo xtask verus` run checks it: find `azure_double::graph::range::page` under the `azure-double-graph-proof` root of the JSON summary. The checker tests above include its fault case, a page that offers a continuation after an exact final page. Its cost appears in that root's `duration_ms`. Before the ARM API version proof was added, a run of the state store and Graph proofs on 16 virtual CPUs, with dependencies already compiled, took 77,250 milliseconds for the state store root, including `vstd`, and 1,851 milliseconds for the 8 verified functions of the Graph page range root.

The proof covers `range::page` and the paging walk in the same file. Repeat it, and revise its `ensures` clause or proof, when a change alters the arguments or result of `range::page`, the page sizes it accepts, how the next offset relates to the page end, or what `page_with_size` does with the page: for example skipping or taking by anything other than the page's start and end, adding a page cap outside `range::page`, or computing a continuation without `page.next`. A change to filtering, ordering, `@odata.count`, the cursor encoding or the link needs only the ordinary tests.

### ARM API version selection proof

The [ARM proof manifest](../crates/azure-double-arm/verus/Cargo.toml) builds `src/api_version.rs`, which the production Resource Manager library also compiles. The proof checks `azure_double_arm::api_version::select` under the `azure-double-arm-api-version-proof` root. Its checker control changes the function to accept the first value even when there are repeated fields; the false postcondition must fail. The registered client and HTTP tests continue to check normal reads, missing and unsupported values, authentication order, field parsing, and the order of repeated values in refusal messages.

The proof takes the already-parsed values and the operation's supported versions. It does not prove query parsing, the mapping to HTTP errors, message formatting, authentication, subscription lookup, or that this contract matches Azure. Rejecting every repeated field, including identical repetitions, and listing values in request order are Azure Double's choices. Repeat the proof and its control when the selection decision or its production call changes; repeat the HTTP tests when parsing, authentication order, response rendering, or error details change.

### Update the verifier

When changing the verifier, check the required Rust and Z3 versions, update the archive checksum, the matching `vstd` pin and each proof's lockfile, and repeat the offline check and the checker tests.

## Terminal tests

On Linux, the [CLI tests](../crates/azure-double/tests/cli.rs) whose names start with `cli::terminal::` run the executable on a pseudo-terminal to check the help banner. They create the pseudo-terminal with the `script` command from util-linux. Before you run them, check that `script --version` prints a line that starts with `script from util-linux`. To run only these tests, run `cargo test --locked -p azure-double --test main cli::terminal::`.

If `script` isn't on the `PATH`, each of these tests fails with a panic message that starts with `script from util-linux starts:` and names the error. The `cargo test` command then exits with status 101. On other operating systems, Cargo doesn't compile these tests, so `cargo test` neither runs nor lists them. To check the banner from another operating system, run them on Linux, such as in a Linux container.

## Bind tests

Run the [bind tests](../crates/azure-double/tests/bind.rs) with `cargo test --locked -p azure-double --test main bind::`. On Linux, a successful TCP probe counts only if the listening socket belongs to the Azure Double process started by that test. The tests read that child's socket descriptors and the kernel TCP tables in `/proc` to tell its listeners apart from another process listening on the same port at a different address. Run the tests where they can read those entries; a permission error or ambiguous observation fails the test. A service that `--bind` moves to another address can have the portal's port number there, so a check that the portal isn't on that address first checks that the child owns the listener there. Only then does it send `GET /api/management` and compare the answer with the portal's answer at 127.0.0.1. A listener of another process counts as not the portal, and gets no request.

## OpenSSL certificate tests

The [OpenSSL certificate tests](../crates/azure-double-tls/tests/name_constraint_openssl.rs) check the installation root with the `openssl` command. They build only with the `engine` feature of `azure-double-tls`. `cargo xtask ci` compiles them for Clippy but doesn't run them. When `openssl` isn't on the `PATH`, each test fails with a panic message that starts with `could not start openssl`. To run them, run this command from the repository root:

```shell
cargo test --locked -p azure-double-tls --features engine --test name_constraint_openssl
```

With OpenSSL 3.0, the target reports `test result: ok. 5 passed`. The [certificates design](design/certificates.md#tests) explains what the tests check.

## Certificate command tests

The tests in the following table check the [certificate commands](cli.md#manage-the-installation-root) and [`cloud settings`](cli.md#print-client-settings) with programs outside the Rust toolchain, so each one builds only with a feature of `azure-double`. `cargo xtask ci` compiles them for Clippy but doesn't run them. The [Coverage workflow](continuous-integration.md#test-coverage) runs all of them except `cloud_settings_python` and `cloud_settings_javascript`. A test fails, rather than being skipped, when a program it needs is missing.

| Test target | Feature | Needs | What it shows |
|---|---|---|---|
| [`certificate_env_curl`](../crates/azure-double/tests/certificate_env_curl.rs) | `engine` | `sh` and `curl` | curl connects with certificate checks on, using the `env` settings or the `export` file, and no trust store changes. |
| [`certificate_env_dotnet`](../crates/azure-double/tests/certificate_env_dotnet.rs) | `engine` | `sh` and the .NET 10 SDK or later | A .NET `HttpClient` connects with the `env` settings, still trusts the system's roots, and no trust store changes. It restores no packages, so it runs without a network. |
| [`cloud_settings_python`](../crates/azure-double/tests/cloud_settings_python.rs) | `engine` | `sh`, Python 3 with pip, the packages in its [requirements file](../crates/azure-double/tests/clients/cloud_settings_python/requirements.txt) in the directory `PIP_FIND_LINKS` names, and no network interface but loopback | A client built from the root trust line, environment, and Python section that `cloud settings` prints, unchanged, with azure-identity 1.27.1 and azure-mgmt-resource-subscriptions 1.0.0, can't validate Azure Double's authority: it asks `login.microsoftonline.com` about the authority, the request fails, and the client lists nothing, as the snippet's gap says. Python Requests from the same packages connects to Azure Double with certificate checks on with the Python section's `REQUESTS_CA_BUNDLE`, and fails the check without it. |
| [`cloud_settings_javascript`](../crates/azure-double/tests/cloud_settings_javascript.rs) | `engine` | `sh`, Node.js and npm, the packages in its [lock file](../crates/azure-double/tests/clients/cloud_settings_javascript/package-lock.json) in npm's cache, and no network interface but loopback | A client built from the root trust line, environment, and JavaScript snippet that `cloud settings` prints, unchanged, with @azure/identity 4.14.1 and @azure/arm-resources-subscriptions 2.1.1, can't validate Azure Double's authority: it asks `login.microsoftonline.com` about the authority, the request fails, and the client lists nothing, as the snippet's gap says. |
| [`certificate_browser_profile`](../crates/azure-double/tests/certificate_browser_profile.rs) | `engine` | `node` 22.13 or later, for `node:sqlite` | SQLite reads the database `trust --browser-profile` writes as intact and holding only the installation root, a TLS verifier that trusts only that row accepts the authority's certificate, and `trust` and `untrust` leave a database with another certificate unchanged. |
| [`trust_store`](../crates/azure-double/tests/trust_store.rs) | `trust-store` | An Azure Linux 4 container, run as root, with TCP ports 7400 to 7404 and UDP port 53 on 127.0.0.1 free | `trust`, `untrust`, and `rotate` change the system trust store only as they say, `untrust` restores it, and `rotate` leaves one root. When the rebuild fails or is interrupted, a later command finishes it. Each of the three refuses to change the system trust store for a user other than root. `status` names the trust gap, each served name that its settings don't send to loopback, and each listener whose certificate doesn't chain to the root, and says why when it can't check root trust; it sends no DNS query and changes nothing. An IPv4-only client, for which the test looks the Queue Storage name up with `getent` and connects curl to the address it finds, reaches the listener once it has the bind address that `status` suggests. Under each addressing, `start` prints the same on a machine that's ready, with the root trusted, the resolver setting in place, and the cloud registered in a stand-in Azure CLI, as on one that isn't. While it serves and after it stops, it changes no file under `/etc` or in another trust store, no Azure CLI or PowerShell configuration, and no served name's resolution, and it runs neither client. `status` on the unready machine reports exactly the gaps that machine has. The `start` tests send each lookup that reaches DNS to a stand-in DNS server on 127.0.0.1, so none leaves the machine, whatever network the container has. |

Run `certificate_env_curl`, `certificate_env_dotnet`, and `certificate_browser_profile` from the repository root:

```shell
cargo test --locked -p azure-double --features engine --test certificate_env_curl --test certificate_env_dotnet --test certificate_browser_profile
```

The `cloud_settings_python` and `cloud_settings_javascript` tests are built only for Linux, so run them on a Linux host or in a Linux container, and expect one passing test per target. On macOS or Windows the command can succeed after running no test. Their clients install their packages with no package index. The tests fail while the machine has a network interface other than loopback, so the client's request to `login.microsoftonline.com` never leaves the machine. Download the Python packages into a directory and fill npm's cache first, with network access, then run the tests with networking disabled, such as in a container started with `--network none`, sharing that directory and npm's cache, and with `PIP_FIND_LINKS` naming the directory:

```shell
python3 -m pip download --require-hashes -d "$HOME/.cache/azure-double-wheels" -r crates/azure-double/tests/clients/cloud_settings_python/requirements.txt
(cd crates/azure-double/tests/clients/cloud_settings_javascript && npm ci --ignore-scripts)
PIP_FIND_LINKS="$HOME/.cache/azure-double-wheels" cargo test --locked -p azure-double --features engine --test cloud_settings_python --test cloud_settings_javascript
```

The `trust_store` tests change the trust store of the system they run on, so run them only inside a disposable container, never on your own machine. They refuse to run outside a container or as a user other than root, and they must run one at a time. They need no network: the test that compares where the served names resolve sends each lookup that reaches DNS to a stand-in DNS server on 127.0.0.1. Fetch the crates first, with network access, then run the tests with `--network none`, as the [trust store job](continuous-integration.md) of the CI workflow does for every pull request and every push to `main`.

Run these blocks in one Bash session at the repository root on an x86-64 Linux host with Podman. Build the [dev image](dev-container.md) with the guide's `podman build` command, give it a tag unique to this run, and set `image` to that tag. The first container fetches the locked crates into a new volume:

```bash
set -o pipefail
registry=double-trust-store-$(cat /proc/sys/kernel/random/uuid)
podman volume create "$registry"
podman run --rm --volume "$registry:/home/dev/.cargo/registry" \
  --volume "$PWD:/workspaces/double:ro" --workdir /workspaces/double \
  "$image" cargo fetch --locked
```

The second runs the tests as root, with the `dev` account's toolchain and those crates, and no network. The checkout is read-only, so the build goes to the container's `/tmp` and is removed with it. The last command removes the crates' volume:

```bash
podman run --rm --network none --user root \
  --volume "$registry:/home/dev/.cargo/registry" \
  --volume "$PWD:/workspaces/double:ro" --workdir /workspaces/double \
  --env RUSTUP_HOME=/home/dev/.rustup --env CARGO_HOME=/home/dev/.cargo \
  --env CARGO_TARGET_DIR=/tmp/target --env CARGO_NET_OFFLINE=true \
  "$image" cargo test --locked -p azure-double --features trust-store --test trust_store -- --test-threads=1
podman volume rm "$registry"
```

Each target prints its test totals. Check that the run reports no failed or ignored tests.

## Release file tests

`cargo xtask package` builds the Linux release of `azure-double`: an installer, a `tar.gz` archive, and `SHA256SUMS`, in `target/package`. `cargo xtask artifact-check` then installs that release in a clean Azure Linux 4 container, with no network, source tree, or compiler, and checks the installed CLI and every listener of `azure-double start`. The check needs Podman on the `PATH`, so `cargo xtask ci` doesn't run it. For every pull request, the `runtime (release artifacts)` CI jobs run the [artifact tests](../xtask/tests/artifact.rs) on x86-64 and arm64 Linux. Those tests build the release and run the check, so running them yourself is optional. The task builds only Linux targets. On x86-64 Linux, run the commands below. On arm64 Linux with Podman, install musl's C compiler and run `cargo xtask package --target aarch64-unknown-linux-musl` in place of the first command, as [Development tasks](xtask.md#cargo-xtask-package) describes.

```shell
cargo xtask package
cargo xtask artifact-check
```

The check prints `ok` for each check that passes and exits with status 0 when all of them pass: 12 for the local build, plus one per distribution for a static build. [Development tasks](xtask.md#cargo-xtask-artifact-check) lists the checks and shows the output, and the [CLI guide](cli.md#install-the-cli) describes the release files and how users install them. The [artifact tests](../xtask/tests/artifact.rs) build only with the `engine` feature of `xtask`. They run the check with Podman, and fail when Podman isn't on the `PATH`:

```shell
cargo test --locked -p xtask --features engine --test artifact
```

## Container image test

The [`container_image`](../xtask/tests/container_image.rs) test checks the [container image](container-image.md) that [`container/Containerfile`](../container/Containerfile) builds. It builds only with the `engine` feature of `xtask`, so `cargo xtask ci` doesn't run it. It builds the image with Podman from the Linux x86-64 executable that `AZURE_DOUBLE_LINUX_BINARY` names, runs it with a read-only root file system and the portal's port published on loopback, waits for the portal's readiness answer, runs a management operation, and checks that the container runs as user `65532` and writes the installation root under `XDG_STATE_HOME`. It fails, rather than skips, when Podman or the executable is missing. Run it after a change to the recipe or to where Azure Double keeps its state:

```shell
cargo build --release --locked --package azure-double
AZURE_DOUBLE_LINUX_BINARY=target/release/azure-double cargo test --locked -p xtask --features engine --test container_image
```

The target reports `test result: ok. 1 passed`.

## Azure run's container test

The [`engine_tests`](../xtask/src/acceptance_suite/azure/engine_tests.rs) module checks that a [run against Azure](run-suites-against-azure.md#the-recording) leaves no unchecked exchange behind. It builds only with the `engine` feature of `xtask`, so `cargo xtask ci` doesn't run it, and the `exchange capture` CI job does. It starts the container that a run starts, with a script that writes a synthetic exchange in the program's place, and needs no Azure. For a run that finishes, one that is refused, and one that is interrupted, it checks that the engine's log, the container's files, and the mounted folder don't hold the exchange, and that the container is removed. Run it after a change to how a run starts its test program:

```shell
DOUBLE_TEST_IMAGE="$(cat xtask/ci/azure-linux-image)" cargo test --locked -p xtask --features engine --bin xtask engine_tests
```

The target reports `test result: ok. 1 passed`.

## Factory prompt-check tests

The [factory prompt-check tests](../factory/checks/prompts/tests/prompts/support.rs) use temporary storage for inputs and reports, not executables. They run the Cargo-built `runner` directly and link the `acceptance` stand-in beside the test executable, so the workflows can run with execution disabled in the temporary directory.

## Pre-commit hook

The pre-commit hook in [.githooks/pre-commit](../.githooks/pre-commit) runs rustfmt and Clippy at the workspace lint levels before each commit, then [cargo xtask lint --staged](xtask.md#cargo-xtask-lint-content), which checks the staged files' content, such as their final newlines. It stops the commit when any check fails. Clippy runs with the same arguments as the `clippy` step of `cargo xtask ci`. The hook checks a copy of the staged files in `target/pre-commit/staged`, so unstaged edits and untracked files don't change the result. Each commit writes only the files that changed in that copy, so Cargo rebuilds only what they affect. The first commit in a worktree builds the whole workspace. Two commits at once in one worktree aren't supported. Each worktree builds in its own `target/pre-commit` and ignores `CARGO_TARGET_DIR`, because a build directory shared with another worktree or clone can hold a newer result for the same path and hide a finding. It uses the toolchain pinned in [rust-toolchain.toml](../rust-toolchain.toml). On Windows, the hook checks the tests that compile for Windows. Platform-specific tests are left out, such as those that run shell-script stand-ins, use Unix permissions or signals, or check a Linux release target. The release-artifact tests in [xtask/src/artifact_check.rs](../xtask/src/artifact_check.rs) create symbolic links, so running them on Windows needs Developer Mode or the permission to create symbolic links.

After the checks pass, the hook runs [cargo xtask screenshots](xtask.md#cargo-xtask-screenshots) with `--hook`, which lists the portal pictures that the commit puts out of date and says that it's fine to commit without them. This step never stops the commit, and it never builds, takes, overwrites, or stages a picture. It lists a picture again only after its sources change, and remembers what it listed in the Git directory.

Git doesn't run hooks from a fresh clone. If the [pull request instructions](../.github/instructions/pull-requests.instructions.md) require hook setup, run this command once from the repository to turn on the hook for the clone and its linked worktrees:

```shell
cargo xtask hooks
```

The [task](xtask.md#cargo-xtask-hooks) changes nothing when you already use a hook path or a hook of your own, and says how to run both. To turn the hook off, run `git config --unset core.hooksPath`. The hook's tests in [xtask/tests/commit_hook.rs](../xtask/tests/commit_hook.rs) commit in small scratch repositories inside the test run's temporary directory and never change your Git configuration. Each repository holds one crate under this workspace's lint levels and lint configuration, so the hook applies the workspace's rules without building the workspace. It also holds a stand-in `xtask` crate that takes the place of the content rules.
