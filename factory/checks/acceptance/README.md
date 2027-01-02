# Acceptance check

The acceptance check runs a suite's released clients, unchanged, against the packaged product with no external network. It exits 0 only when every required scenario passes, and, when asked, when the same suite fails against a product that can't answer. The factory's service-build workflow runs it as the last check, and a nonzero exit sends the run back to check-and-repair.

Before it starts anything, the check traces each required scenario to its specification pack case. A required scenario runs only when its case has a settled expected result, a source with a location, a license, and either a version or a retrieval date with the cited content, and a client release that a suite client declares. The check confirms that these fields are present. It doesn't open the source location or confirm what kind of document it is. If any required scenario doesn't trace, no scenario runs.

## Syntax

From the root of an Azure Double checkout, run:

```console
cargo run --locked -p factory-acceptance-check -- --image <product image> --suite <suite file> --report <report file> [--timeout <seconds>] [--control] [--build-image [--disable-selinux-labels]]
```

| Option | Required | Description |
|---|---|---|
| `--image` | Yes, without `--evaluation` | The packaged product image, as a digest, ID, or local name. The check never pulls an image, so it must already be in the local Podman store. |
| `--suite` | Yes, without `--evaluation` | The suite file, described in [Suite file](#suite-file). |
| `--evaluation` | No | A check-and-repair evaluation file that supplies the image and suite. See [Evaluation form](#evaluation-form). |
| `--report` | Yes | Where to write the JSON report. The check overwrites an existing file. `-` writes the report to standard output only. |
| `--timeout` | No | Seconds each runner may take before Podman stops it, as a whole number above zero. Default `600`. |
| `--control` | No | After the product passes, run the suite against a control product. See [Control run](#control-run). |
| `--replay` | No | A plan of a service page's demonstrations to run in the product image instead of the suite's clients. See [Replay form](#replay-form). |
| `--build-image` | No | Run the check's own cargo commands in the pinned build image instead of with the host's cargo. Combines with every form. See [Build image](#build-image). |
| `--disable-selinux-labels` | No | With `--build-image`, run the run harness's container without SELinux labelling. See [SELinux hosts](#selinux-hosts). |

For a suite with `addresses`, set the `ACCEPTANCE_TOOLS_IMAGE` environment variable to the suite's `tools` reference. It records that you, not the suite, approve the image that gets `NET_ADMIN`. See [Link-local addresses](#link-local-addresses).

### Evaluation form

To run the image and suite that a check-and-repair evaluation records, name the evaluation file instead of the image and suite:

```console
acceptance --evaluation <evaluation file> --report <report file> [--timeout <seconds>] [--build-image]
```

The check runs the product image in the evaluation's `package.image` with the suite in its `package.suite`, read relative to the current directory, and turns on `--control`. `--evaluation` can't be combined with `--image` or `--suite`. An evaluation without `package.suite` exits 2 and says to rerun check-and-repair, whose prompt writes the suite and its specification pack. `--image` takes only an image: a value that names an existing file exits 2 and points to `--evaluation`.

### Replay form

To run a service page's demonstrations on the accepted product, name a plan file:

```console
acceptance --replay <plan file> --image <product image> --suite <suite file> --report <report file> [--timeout <seconds>] [--build-image]
```

The plan is a JSON object with two arrays: `setup`, the variables a reader sets first, such as `export ENDPOINT=http://127.0.0.1:8080`, and `demonstrations`, the shell commands the page shows in `console` blocks, in page order. Setup runs no command. Each entry must be `NAME=value` or `export NAME=value`, with an upper-case name other than `HOME`, `PATH`, and `PWD`, a value of only letters, digits, and `._:/@%+,=-`, and a name that a demonstration expands as `$NAME` or `${NAME}`. Any other entry is refused before any container starts, and with `--build-image` before the check provisions anything or runs any engine command: the report then records setup status 2 with the reasons, and no demonstration runs. So nothing the page doesn't show can write a configuration file, such as a `.curlrc`, set a variable a program reads without the page expanding it, such as `PYTHONPATH`, or leave a process answering in the product's place. Otherwise the check starts the product and the name recorder from the suite as in [How a run works](#how-a-run-works), steps 2 to 4, and runs the boundary probe of step 6. It then runs one container from the product image in the product's namespace, with Bash as its entry point, a read-only file system with new temporary file systems such as `/tmp`, and only the setup's variables beside the image's own, and doesn't validate the pack or start any client. That container makes a new empty directory under `/tmp` its working and home directory, runs each demonstration there in order in one Bash shell without startup files, and records its exit status and everything it printed. `--timeout` bounds the whole container. `--replay` can't be combined with `--evaluation` or `--control`.

What a demonstration does itself shows on the page, and the replay doesn't stop it: a command that prints text of its own, such as `echo`, or one that reads the replay's marker from the script's command line and prints lines that look like a later command's result.

The report records `setup` as `{"commands", "status", "output"}`, with status 0 when the replay gave the demonstrations the setup's variables and `demonstrations` as one `{"command", "status", "output"}` for each plan command, with a `null` status for a command the container never reached. It records `product`, `images`, `run`, `engine`, `environment`, `inventory`, `destinations`, and `reasons` as an acceptance run does, and `replayed` in place of `accepted`. The check exits 0 when the replay ran inside the boundary with no reasons, whatever each command's status, 1 when it has reasons, and 2 when it couldn't run. The factory's `prompts` check, not this one, compares the page with the transcript.

### Build image

The Linux build image gets a scratch clone of the committed `HEAD`. Git uses LF line endings for text by default in this clone, even on Windows. Explicit line endings and `-text` rules in `.gitattributes` still apply. The check leaves the host's Git settings and working files unchanged.

The check runs two cargo commands of its own: the run harness, `cargo xtask run`, and the pack validator, `cargo run -p factory-schemas`. Without `--build-image` they run with the host's cargo, which then compiles with whatever toolchain the host has. With `--build-image` they run in the pinned build image, as the CI job that drives the engine from a container does, so they compile with the toolchain [rust-toolchain.toml](../../../rust-toolchain.toml) pins and this check needs no cargo on the host. The factory's `prompts` check passes `--build-image` from step contract 13, which the service-build workflow's acceptance and replay commands, the docs workflow's replay, and the version-update workflow's exercise of its candidate pass or exceed, unless `DOUBLE_ACCEPTANCE_HOST_CARGO=1` is set in its environment; that explicit opt-out is the only way such a run keeps the host's cargo. A run on an earlier contract, including one whose frozen commands pass no `--contract`, keeps the host's cargo unless `DOUBLE_ACCEPTANCE_BUILD_IMAGE=1` opts it in; the opt-in changes only where cargo runs, not what is checked. `prompts` refuses to run, exiting 2, when both variables are set.

Each such run provisions its own image from a local toolchain image, and downloads no toolchain. `DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE` names an image on this machine built from [.devcontainer/Containerfile](../../../.devcontainer/Containerfile) with the build arguments [xtask/ci/build-args.sh](../../../xtask/ci/build-args.sh) prints, such as the [dev container](../../../docs/dev-container.md) image; the check never pulls it. The check accepts the image on facts the engine reports, not on its labels, which any image can carry: the layers of the base image [xtask/ci/azure-linux-image](../../../xtask/ci/azure-linux-image) pins must begin the image's layers, and `rustc --version`, run in the image with no network and `--pull=never`, must report the channel [rust-toolchain.toml](../../../rust-toolchain.toml) pins. Both pins are read from the worktree's committed `HEAD`, and the pinned base image must be on this machine too, because the check never pulls it. It fails, naming the missing image, the base image whose layers the image lacks, or both Rust versions, before it provisions anything. Provisioning then starts from the ID of the image it checked, not from the name `DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE` gives, so a build that moves that name meanwhile doesn't change what is provisioned.

The check clones the committed `HEAD` into a scratch folder, starts a container of the toolchain image as root, and runs [xtask/ci/provision.sh](../../../xtask/ci/provision.sh) `system`, `engine-client`, and `crates` in it, with `PORTAL=false` unless the run has an input cache: from an input cache, `system` installs the whole list the cache keys its system packages by, Node.js included. `system` installs the system packages, and `engine-client` installs the remote Podman client named `podman`, both from the base image's own package repository; with `DOUBLE_INPUT_CACHE`, both install from the cache's system packages with every repository off. `crates` runs `cargo fetch --locked` as `dev`, from the registry the Cargo settings file `DOUBLE_CARGO_CONFIG` names, or from the input cache `DOUBLE_INPUT_CACHE` names. One of the two is required: with neither, the check fails before it provisions anything and fetches no crate. The settings file must replace crates.io with a sparse registry it defines, `[source.crates-io] replace-with = "<name>"` and a `[source.<name>]` table whose `registry` is a `sparse+https://` or `sparse+http://` URL; the source's name must be a bare TOML key. A sparse registry is the one source kind accepted, because `provision.sh crates` empties the image's registry cache before `cargo fetch`, so a cache the toolchain image already holds can't stand in for the configured registry's, removes the settings after `cargo fetch`, and links the one registry cache the fetch filled under crates.io's name, failing if the fetch filled more than one; only a sparse registry's cache resolves offline that way: a `directory`, `local-registry`, or `git` source, or a registry whose index is a git repository, is refused, so for vendored crates use an input cache, `DOUBLE_INPUT_CACHE`. The file may set only where `cargo fetch` gets the crates, in `[source]`, `[registries]`, `[registry]`, `[http]`, and `[net]`; it may replace no source but crates.io, and any other setting, such as `[build]` or `[patch]`, is refused, because the cargo commands that follow don't read the file. The check reads the settings file once, before provisioning, as TOML, so quoted keys, dotted keys, and inline tables work, and refuses any other file before it runs an engine command. It copies the settings into the container rewritten in canonical form: standard table headers with bare keys and one `key = value` line per setting, with no multi-line strings, which the check refuses. `provision.sh crates` reads only that form and refuses the same settings again before `cargo fetch`, so cargo never falls back to crates.io; run directly, it needs settings written in that form. No step downloads a toolchain; `crates` runs `rustup run` only to check, with no network, that the image has the toolchain `RUSTUP_TOOLCHAIN` names, the channel the check reads from the committed `rust-toolchain.toml` and passes in. From an input cache, `crates` also installs the pinned cargo-deny release, the advisory database, and the portal's npm packages into the image's clone, each checked against its digest, because the workspace tests that the build-the-fake check's package build runs call `cargo deny` and build the portal. With `DOUBLE_CARGO_CONFIG`, the image has none of them, and those tests fail. Uncommitted changes don't reach the image. Setting both `DOUBLE_INPUT_CACHE` and `DOUBLE_CARGO_CONFIG` is an error. The check commits the container as a temporary image tagged with a key of the toolchain image's ID, the committed tree, and the package source, and runs the cargo commands from the ID the commit reports. Each run creates a new log, `provision-<run ID>.log`, beside the report, or under the worktree's `target/acceptance/<run ID>/` when the report goes only to standard output, and never opens an existing one, so two reports in one folder, such as acceptance's and the replay's, keep separate logs. The log records each engine command that provisioning runs, the `rustc --version` probe and the target volume's creation included, with its standard output, standard error, and exit status; the facts the check accepted the toolchain image on, its ID, the base image whose layers begin its layers, and the version `rustc` reported; the engine socket the run harness gets and where it came from; the worktree's and run storage's bind mounts; both resolved cargo container commands; and what cleanup removed. The engine's read-only queries, the image inspections, `podman info`, and the label checks on what it creates and removes, appear only as the facts they established, and each removal as one `cleanup:` line. The socket, the mounts, and the two commands also go to standard error. The check names the log on standard error as `Provisioning log: <path>` and in the report as `provision_log`. The log outlives the check's cleanup, so a successful provisioning still records what each step fetched and from where.

With `DOUBLE_INPUT_CACHE`, the check reads the cache on the engine's host after it inspects the toolchain image and before the `rustc` probe. A container of the toolchain image with no network, the cache mounted read-only, `--rm`, and the capabilities the other containers drop, checks that the cache holds the system package list under the commit's key, each package that list names, the remote Podman client included, and each crate the committed `Cargo.lock` locks. When any is missing, the check names every missing item and exits 6 before any provisioning step, as [the input cache](../../../docs/hermetic-runs.md#input-cache) describes. It checks only that each file is present, so the provisioning steps still refuse a cached file whose content fails its check, and check npm packages, cargo-deny, and the advisory database when they install them.

When this machine lacks what provisioning needs, such as a crate in the input cache, the local toolchain image, a package source setting, or an engine service that can start, the check prints why and exits 6, not 2. The factory runner then counts no attempt and waits for the environment to be repaired ([Blocked runs](../../runner/README.md#blocked-runs-and-the-run-record)). That includes a crate, toolchain, or base image that only the commit being checked locks or pins. For a missing crate, fill the input cache from a checkout of that commit. Filling the cache installs no image, so for a missing base image or toolchain, do what the error says: pull the base image that commit pins, then rebuild the local toolchain image from that commit.

So `--build-image` needs, on the machine: rootless Podman; the toolchain image; and exactly one of two package sources: `DOUBLE_CARGO_CONFIG`, naming a Cargo settings file that replaces crates.io with a sparse registry, together with the base image's package repository, or `DOUBLE_INPUT_CACHE`, naming an input cache that `cargo xtask input-cache <directory> crates deny npm system` filled. The system packages include the remote Podman client, so a cache filled before that needs its `system` part filled again, and a cache filled before the build image took cargo-deny and the portal's packages from it needs its `deny` and `npm` parts filled. Fill the `deny` part again before the advisory database grows too old for cargo-deny, as [the input cache](../../../docs/hermetic-runs.md#input-cache) describes.

Each cargo command then runs in a new container of that image with no network, as `dev`, whom `--userns keep-id` maps to the host user, with `CARGO_NET_OFFLINE=true`, `CARGO_INCREMENTAL=0`, and `CARGO_PROFILE_DEV_DEBUG=0`, as the CI job sets, and with `RUSTUP_TOOLCHAIN` set to the committed channel and `RUSTUP_AUTO_INSTALL=0`, so an uncommitted `rust-toolchain.toml` in the worktree neither chooses another toolchain nor starts a download. Every container the check starts for the build image, the toolchain probe, the provisioning container, and both cargo containers, adds no capability, doesn't run privileged, and drops `CAP_NET_ADMIN` and `CAP_SYS_ADMIN`, so it meets the inventory's capability rule whatever the engine's default capabilities are. The container mounts the worktree read-only at the same path, or for a Windows drive path such as `C:\src\double`, at `/mnt/c/src/double`, where the Podman machine mounts the drive, and the worktree's `target/hermetic` read-write on top, so the harness's run storage is the worktree's own. The check refuses a network path. It mounts a build cache volume of its own as `CARGO_TARGET_DIR`, or the volume of its reuse scope when one [keeps the build cache between checks](#keep-the-build-cache-between-checks). Only the run harness gets the engine's socket, so it removes the run's containers through the same engine the check uses; the pack validator, the product, the name recorder, and the clients get none. An enforcing SELinux host denies the harness the socket unless you [turn its labelling off](#selinux-hosts). When the local engine isn't serving its socket, the check starts `podman system service` on a socket in its scratch folder, or in a private folder under `/tmp` when that path is too long for a Unix socket, and fails with the service's output when the service can't start. The check settles the socket before it provisions, so an engine the harness can't reach fails the check before any image is built.

Before it starts anything, the check checks that the worktree's `target` and `target/hermetic` are directories inside the worktree that no symbolic link or junction redirects, as the run harness does, and fails otherwise. Each run has its own ID, from the committed tree and a random value, and prints it to standard error as `Build image run ID: <id>`. The check names the container, image, and volume it creates after that ID and labels each of them, and each cargo command's container, with `org.azure.double.acceptance=<id>`.

When the check returns, it stops the service it started and removes the container, image, volume, and scratch folder it created. It leaves a volume that a [reuse scope](#keep-the-build-cache-between-checks) keeps. It records each container, image, and volume for cleanup before the engine command that creates it runs, so a failure right after the engine created one, such as a failed write to the provisioning log, still removes it. That includes the `rustc` probe, `double-<id>-acceptance-rustc`, and every cargo container, `double-<id>-acceptance-cargo-<n>`, whose name the check reserves before it starts the container: they run with `--rm`, but one the engine created and then failed to run or remove is still removed, before the image and volume it would keep in use. It keeps each one on its cleanup list until the engine has removed it or reports it gone, and removes containers before the image and volume, so a removal that fails while the check runs is tried again when it returns, before the image the container was made from. It removes a resource only when the resource carries its own run's label, so on an engine that several clients share, it never removes another run's resources; a resource with another run's label fails the cleanup instead. Anything an interrupted run leaves behind can be removed by its label, with `label=org.azure.double.acceptance=<id>` for one run or `label=org.azure.double.acceptance` for every run:

```console
podman rm --force --filter label=org.azure.double.acceptance
podman image prune --all --force --filter label=org.azure.double.acceptance
podman volume prune --all --force --filter label=org.azure.double.acceptance
```

`podman volume prune` removes only anonymous volumes without `--all`, and the build cache volume is a named volume.

#### Keep the build cache between checks

By default each check compiles in an empty build cache volume, so a check that builds the workspace compiles every crate again. Set `DOUBLE_BUILD_CACHE_SCOPE` to a reuse scope, such as the factory run's name, and the checks of that scope share one volume, which outlives them. The scope is 1 to 32 lowercase letters or digits, with optional interior hyphens; the check refuses any other value before it runs an engine command. Set the variable in the environment that starts the checks, such as the factory runner's. The acceptance check and the `prompts` check both read it. Unset or empty, nothing changes.

With a scope, the check still provisions an image of its own and removes it, with its containers. Only the volume differs:

- The volume is named `double-scope-<scope>-target-<key>` and labelled `org.azure.double.acceptance=scope-<scope>`, in place of a run ID. The key is a hash of the toolchain image's ID, the packages `rpm -qa` lists in the provisioned container, the package source, and the worktree's path. Another scope, worktree, toolchain image, set of system packages, or package source gets another volume.
- The first check of the scope creates the volume. Each later check mounts it. A volume of that name with another label fails the check.
- The check prints `Build cache volume: <name>, created for the reuse scope <scope>, and kept when the check returns`, or `reused` in place of `created`, on standard error and in the provisioning log. The log also records the `rpm -qa` list. So a result's log says which volume it compiled in and whether an earlier check filled it.

A check that passes in the scope's volume then runs again from an empty one, and only that second result counts. That holds for the check that created the scope's volume too, because another check of the scope can mount that volume before the creator's first cargo command runs. So no passing result depends on what another check compiled. The second run compiles in a volume of the check's own, whose name comes from the check's run ID. The check removes it when it returns, while the scope's volume stays. Until then the engine's disk holds both volumes. The acceptance check runs all its commands again, the product and the suite among them, under a new run ID, and reports only the second run. The `prompts` check repeats the step's cargo commands in the build image, and `prompts --xtask-coverage` repeats its task, so it prints its output twice. The check prints `Build cache volume: the check passed with the scope's volume, so it runs again in <name>, which is empty, and that result decides` on standard error and in the provisioning log.

A check that fails in the scope's volume reports that failure and doesn't run again. A scope therefore saves time on the checks that fail in a volume an earlier check filled, and costs time on every check that passes. A check that creates the volume and passes compiles everything twice.

A check that reuses a volume reuses only the dependencies in it that come from a registry or a Git repository. Before its first cargo command in a checkout, it runs `cargo metadata --locked` there to list the local crates: the workspace's own, and any path dependency outside the workspace. It then runs `cargo clean --locked` with a `--package` option for each one. Both run in containers with the volume mounted and no network. A checkout is the worktree or the image's clone of the committed `HEAD`, and the check cleans only the ones its commands build. The command then compiles each local crate from the source it has, whatever the times of its files. Cargo decides by file times whether a local crate is current, and a source file can be older than an artifact that an earlier check built from other source: a file restored with an old time, or an engine host whose clock runs ahead. So the check doesn't leave that decision to Cargo. The check prints `Build cache volume: removed the local crates' artifacts for the worktree, so this check compiles them from its own source` on standard error and in the provisioning log, with `commit` in place of `worktree` for the clone.

When either command fails, for any reason, the command they came before doesn't run, and neither does any later command in that checkout. The failure says `the reused build cache's local artifacts weren't removed`, names the checkout, and gives what Cargo or the engine printed. A check that builds only the commit never reads the worktree's manifest, so an uncommitted edit there can't fail it.

Cargo still decides which other dependencies to compile again, and `CARGO_INCREMENTAL=0` stays set. It compiles a locked dependency again when its version or checksum, the compiler, the profile, or its features change, and none of those depends on a file's time. A local crate that the checkout no longer builds keeps its artifacts in the volume, where nothing reads them. Use a new scope, or remove the scope's volumes, to compile from an empty volume again.

Run one check of a scope at a time, as the factory runner does for one run. Cargo gives a test program the same file name at every commit, so two checks at different commits would run each other's programs. A check that finds a running container with the scope's volume mounted fails and names the container. It looks once, after provisioning and before its first cargo command, so two checks that reach that point in the same seconds don't see each other. Such an overlap can make a check fail, but it can't make one pass, because the run that decides a pass uses a volume of the check's own.

No check removes the volume. Remove one scope's volumes by its label. The command leaves a volume that a container still uses:

```console
podman volume prune --all --force --filter label=org.azure.double.acceptance=scope-<scope>
```

The commands above that filter on `label=org.azure.double.acceptance` alone also remove every scope's volumes.

#### SELinux hosts

The harness's container keeps the engine's SELinux labelling by default. A host that enforces SELinux, such as a Podman machine on an Arm Mac, refuses a labelled container the engine socket, so the harness can't reach the engine. The check then fails and leaves the run's containers behind. Add `--disable-selinux-labels` to `--build-image` on such a host:

```console
cargo run --locked -p factory-acceptance-check -- --image <product image> --suite <suite file> --report <report file> --build-image --disable-selinux-labels
```

The option passes `--security-opt label=disable` to the harness's container only. That turns off SELinux separation for that container, which holds the engine socket. The other containers keep their labelling. The check never turns the option on by itself.

When the factory's `prompts` check runs acceptance, set `DOUBLE_ACCEPTANCE_DISABLE_SELINUX_LABELS=1` in its environment, and it passes the option. The acceptance check refuses the option without `--build-image`, so a run that keeps the host's cargo fails with the variable set.

### Run on Windows and macOS

The check needs rootless Podman, and cargo on the same Linux system unless it runs with `--build-image`, as on the CI engine host. On Linux, both are on the host, so run the check from a checkout there. On Windows and macOS without `--build-image`, run it inside the Podman machine, the Linux virtual machine that Podman uses on those systems, as the machine's own user.

[podman-machine.sh](podman-machine.sh) prepares the machine's user, with no system package and no `sudo`, and installs into two places in the user's home:

- rustup, pinned and checked as in [xtask/ci/prepare.sh](../../../xtask/ci/prepare.sh), and the toolchain in [rust-toolchain.toml](../../../rust-toolchain.toml) go to rustup's usual homes, `${CARGO_HOME:-~/.cargo}` and `${RUSTUP_HOME:-~/.rustup}`.
- The script's own files go to `${XDG_DATA_HOME:-~/.local/share}/azure-double`. Rust links through a C compiler, and the machine has none, so when no `cc` is on `PATH` the script installs [Zig](https://ziglang.org/) 0.17.1 there, pinned by checksum, and writes `cc` and `ar` commands that run `zig cc` and `zig ar` into its `bin` folder, so it never replaces a program of yours. When a native `cc` is on `PATH`, the script uses it and removes any `cc` and `ar` commands an earlier run wrote. Last, it writes an `env` file there that sets `CARGO_HOME` and `RUSTUP_HOME` to the homes it used and puts `$CARGO_HOME/bin` on `PATH`, after the `bin` folder when Zig is the C compiler, so a shell that loads it finds the same toolchain even when it doesn't set those homes.

The script checks each download against its pinned checksum and stops at the first that fails to arrive or to match, without running or unpacking it. Each step keeps what it installed, so when the Zig download fails on a fresh machine, rustup and the toolchain, installed before it, stay installed, and Zig, its `cc` and `ar`, and `env` are not written; running the script again resumes from there. It neither reads nor writes `~/.cargo/config.toml`, so Cargo downloads crates from the registry that the user's own Cargo settings name, or from crates.io when there are none. Running it again downloads only what is missing. This workflow requires an x86-64 Podman machine, the only kind it is tested on; on any other machine, such as an arm64 Mac with Apple silicon, the script stops with an error before it downloads anything.

1. In PowerShell on Windows, or a terminal on macOS, create the machine if you have none, and start it:

   ```shell
   podman machine init
   podman machine start
   ```

   If `podman machine init` reports that the machine exists, only start it. Check that the machine runs containers rootless; the command prints `false`:

   ```shell
   podman machine inspect --format '{{.Rootful}}'
   ```

   If it prints `true`, run `podman machine stop`, `podman machine set --rootful=false`, and `podman machine start`.

2. Open a shell in the machine as its user:

   ```shell
   podman machine ssh
   ```

3. In the machine, clone the repository into the machine's own file system, because a build on a folder shared from Windows or macOS is slow, and prepare the user:

   ```shell
   git clone https://github.com/Azure/double ~/double
   cd ~/double
   bash factory/checks/acceptance/podman-machine.sh
   ```

   The script ends with the versions of `rustc`, `cargo`, and `podman`, and `rustc` reports the channel in `rust-toolchain.toml`. Its last line is the command that loads its `env` file, which step 4 runs.

4. In the same shell, set the environment the CI engine host uses, and pull the pinned Azure Linux 4 image and build the tools image:

   The first command below loads the `env` file from its default place. If you set `XDG_DATA_HOME` for step 3, run the command that step 3 printed last instead.

   ```bash
   . "${XDG_DATA_HOME:-$HOME/.local/share}/azure-double/env"
   export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
   podman pull "$(cat xtask/ci/azure-linux-image)"
   podman build --build-arg-file <(sh xtask/ci/build-args.sh) -t localhost/acceptance-check-tools -f factory/checks/acceptance/Containerfile factory/checks/acceptance
   ```

5. In the same shell, run the check's sample suite, whose product, clients, and tools come from the pinned Azure Linux image and the tools image of step 4. It prints `accepted` last and exits 0:

   ```shell
   product=mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
   suite=factory/checks/acceptance/tests/fixtures/pass.toml
   report="$HOME/acceptance-report.json"
   podman pull "$product"
   cargo run --locked -p factory-acceptance-check --bin acceptance -- --image "$product" --suite "$suite" --report "$report"
   ```

   One sample scenario asks the sample app, not the product, so it would still pass under `--control`, and the sample runs without that option. To run a service's suite, build its product and client images in the machine as the suite's page describes, then set `product` to the product image's ID or name, `suite` to the suite file, relative to `~/double`, and `report` to the file the check writes its JSON report to, and run the same command with `--control` added.

To confirm that the machine is ready before you run a suite, run the container tests in [Run the tests](#run-the-tests) from the same shell. Each later session needs only step 2 and the first two commands of step 4, run from `~/double`; the `env` file restores the Cargo and rustup homes that step 3 used.

## Output and exit codes

The check prints `Run ID: <id>` to standard error first. It then copies each runner's output to standard error, followed by a summary line, `accepted` or `not accepted`, and one indented line per reason. It prints the report to standard output and writes the same JSON to `--report`.

```text
Run ID: 9ac0208a96be2e94-fcdc1f2e9a48de95
required 3: passed 3, failed 0, skipped 0, errors 0, missing 0, excluded 1, not compared 0
accepted
```

| Exit code | Meaning |
|---|---|
| 0 | Every required scenario traced to its specification and passed, and the environment showed no problem. |
| 1 | Not accepted. The report's `reasons` list each scenario that doesn't trace, each failed, skipped, missing, or errored scenario, each environment problem, and each required scenario without a recorded failure under control. |
| 2 | The check couldn't run. The arguments, the suite file, or the specification pack are invalid, the harness couldn't start a run, or the report couldn't be written. Standard error names the problem. |

When a required scenario doesn't trace, the check writes the report and stops before it starts a run, so there's no `Run ID` line:

```text
required scenarios don't trace to the specification pack; no client ran
not accepted
  required scenario product-answers has no case in the specification pack
```

## How a run works

The check starts every container through the [run harness](../../../docs/hermetic-runs.md) (`cargo xtask run`), which names and labels each one with the run ID and removes them at the end. Concurrent runs don't share or remove each other's containers.

1. The check validates the suite's specification pack with the factory's pack validator (`cargo run -p factory-schemas -- validate`) and traces each required scenario, as described in [Specification pack](#specification-pack). If a required scenario doesn't trace, the check stops here, before it starts a harness run.
2. The check resolves each image reference to its local image ID and records it. It starts every container from that ID.
3. Without `addresses`, the product starts with `--network none`, so the run's network namespace has only a loopback interface. With `addresses`, the check first confirms that `ACCEPTANCE_TOOLS_IMAGE` approves the suite's `tools` image and that Podman runs rootless, then a holder starts with `--network none` and owns the namespace, the addresses are added as described in [Link-local addresses](#link-local-addresses), and the product joins the holder's namespace after that setup.
4. A name recorder starts in the run's namespace and listens on 127.0.0.1, UDP port 53. It answers the suite's `hosts` with `127.0.0.1`, reports every other name as not existing, and logs each lookup. The containers have no `/etc/resolv.conf`, so the C library sends lookups to 127.0.0.1.
5. For each client that declares `versions`, the check runs its `version_command` in the client's image, in a container of its own with `--network none`. If an installed version differs from the declared one, the check stops and reports each difference, and no client runs.
6. A boundary probe waits up to `ready_seconds` for the product's `ready` port. It then connects to 1.1.1.1 and 2606:4700:4700::1111 on port 443 and looks up `example.com`. The check stops and reports why if the product isn't listening, if either connection succeeds, or if the lookup gives any answer other than the recorder's "not found".
7. Service clients start, and a readiness probe waits for each of their `ready` ports.
8. Each runner runs to completion in turn. The check copies its `results` file out of the container.
9. The check inspects every container, reads the recorder's log, and removes everything the run created.

Without `addresses`, the product starts with `--network none`, and every container other than the version commands joins the product's namespace. With `addresses`, the holder starts with `--network none`, and the setup container joins the holder's namespace first. The product, the recorder, the probes, and the scenario clients join it after setup, so each one reaches the declared addresses on the shared loopback interface. Client version commands always run in containers of their own with `--network none`. The check gives no container a mount, except scratch space for the product: for each path the product's image declares as a `VOLUME`, which `podman image inspect` lists under `.Config.Volumes`, the product gets a memory-backed mount of its own (`--mount type=tmpfs,destination=<path>`). Without it, Podman would give the path an anonymous volume, which outlives the container. Podman cleans a mount's destination, as Go's `path.Clean` does, and lists the clean path, so the check mounts and records each path in that form: repeated slashes collapse, `.` and `..` resolve, and a trailing slash goes, so `/data/` gets its mount at `/data`, and a path declared in two spellings gets one mount. The tmpfs mount starts with the image's files at that path, nothing in it reaches the host's disk, and Podman removes it with the container, so the run creates no volume. The check also gives no container an `/etc/hosts` entry from the host (`--no-hosts`) or the host's proxy settings (`--http-proxy=false`). The check requests no added capability when it starts a container, except `NET_ADMIN` for the address setup container, which only a suite with `addresses` starts. The inventory reports the capabilities Podman lists when it inspects each container.

## Link-local addresses

A suite's `addresses` lists fixed link-local addresses, such as the managed identity endpoint at 169.254.169.254, that the check adds to the run's loopback interface, so a released client calls its default endpoint with no override. [Link-local addresses](../../../docs/factory/checks/link-local-addresses.md) describes the address setup, the entries the check accepts, the pinned `tools` image a suite with `addresses` names and how you approve it, and what the report records.

## Control run

A test can pass without ever reaching the product: it might check a constant, catch its own connection error, or read a value it wrote itself. A runner's `passed` doesn't show that the product did anything. The control run checks the suite as well as the product. It starts only after the product's own run has no reasons, so a failing product isn't charged for it.

The check starts the suite's `tools` image as the product, running `acceptance-tools control <ready port>`, a listener that accepts and immediately closes every connection on the product's `ready` port, on 127.0.0.1 and `::1`. The listener reports an address it can't bind on standard error, such as `::1` when the namespace has no IPv6, and stops only when it binds neither. Readiness succeeds, but no request gets an answer. Each required scenario must fail under control, and a runner must record that failure with the outcome `failed`; its `detail` should say why, such as the product closing the connection. Any other outcome adds a reason:

- A pass adds `required scenario <id> passed against a control product that closes every connection, so its test never reaches the product`.
- A skip, an error, or no result adds `required scenario <id> was skipped`, `had an error`, or `has no result`, followed by `against a control product that closes every connection; only a recorded failure shows that its test needs the product`. None of them shows that the test depends on the product: a test that errors before it sends a request, or a runner that never reports the scenario, would look the same.

A control session that stopped on an engine error keeps none of its runners' results, even those already read, and adds the single reason `the control session stopped before its runners finished, so none of its results count`, followed by the session's own reasons. A control session in which no runner gave results adds the single reason `no runner gave results against the control product`, followed by the session's own reasons, such as each runner's exit status. Either shows nothing about the tests, so it stands for the per-scenario reasons. The control runs as its own harness run with its own run ID. With `addresses`, it starts its own holder and setup container, as the product's run does, and the check inspects its containers with the same rules as the product's run: each finding adds a reason that starts with `the control session:`. A control run whose cleanup fails adds a reason too, whatever its scenarios show.

## Suite file

A suite is a TOML file. [pass.toml](tests/fixtures/pass.toml) is a complete example: a product and a sample app that each serve HTTP, and a runner that checks both. The check rejects unknown keys: a suite with a key it doesn't define, such as a misspelled `adresses`, exits 2 with `invalid suite: unknown field` before any container starts.

| Key | Required | Description |
|---|---|---|
| `name`, `version` | Yes | The suite's name and version, recorded in the report. |
| `pack` | Yes | The specification pack, relative to the suite file. See [Specification pack](#specification-pack). |
| `tools` | Yes | The image that runs the probes, the name recorder, the control listener, and the address setup, built from [Containerfile](Containerfile). See [Run the tests](#run-the-tests) for the build command. With `addresses`, name it by digest, and set `ACCEPTANCE_TOOLS_IMAGE` to the same reference. |
| `hosts` | No | Host names that resolve to `127.0.0.1`, such as the names clients use for the product. |
| `addresses` | No | Link-local IPv4 addresses in 169.254.0.0/16, each bare or with `/32`, added to the shared loopback interface before the product starts, such as `["169.254.169.254"]`. See [Link-local addresses](#link-local-addresses). |
| `ready_seconds` | No | How long the product and service clients have to start listening. Default `60`. |
| `required` | Yes | Scenario IDs that must each pass. List each ID once. |
| `excluded` | No | A table of scenario IDs and the reason each is left out of the required count. An ID can't be both required and excluded. |
| `product` | Yes | A table with `ready` (the loopback port the product listens on when it's ready), and optional `args` and `env`. `args` follows the image's entry point. |
| `client` | Yes | An array of tables, one per released client, in start order. |

Each `client` table has these keys:

| Key | Required | Description |
|---|---|---|
| `name` | Yes | The client's role name. It can't be `product`, `recorder`, `boundary`, `readiness`, or `results`. In a suite with `addresses`, it also can't be `network` or `addresses`, the roles of the holder and the setup container. |
| `image` | Yes | The released client image. |
| `ready` or `results` | One of them | `ready` makes the client a service that listens on that loopback port. `results` makes it a runner that writes its results to that path in its container. A suite needs one or more runners. |
| `args`, `env` | No | The command after the image's entry point, and environment variables. |
| `versions` | No | A table of the released versions the client contains, such as `{ python = "3.12.16" }`. The check confirms them in the image with `version_command`, records them in the report, and matches them against each scenario's client release. |
| `version_command` | When `versions` is set | The command that prints the installed versions, run in place of the image's entry point. The check adds each name in `versions`, in sorted order, as arguments, and reads one line per name: the version installed in the image. A failed command, a missing or extra line, or a different version is a reason, and no client runs. [pass.toml](tests/fixtures/pass.toml) reads Python's version and package versions with `importlib.metadata`. A client in another language reads the same facts from its own package metadata in the image. |
| `exchanges` | No | `true` makes the check compare the runner's exchanges with Azure's, as [Exchanges](#exchanges) describes. The recording, `azure-exchanges.json`, and the rules, `exchange-rules.json`, are beside the suite file. The check reads both before it starts a container, and stops when it can't. |

## Specification pack

A specification pack is the factory's JSON list of scenario cases. Each case states an expected result, the public source it comes from (a location, license, and version), the API version, and the client release it targets. The [specification pack schemas](../../schemas/README.md) define the format and its validator. [pass-pack.json](tests/fixtures/pass-pack.json) is the pack for the sample suite.

The check runs the factory's validator on the pack. If the validator rejects the pack, the check exits 2. Otherwise each required scenario must meet three conditions, and the check adds a reason for each one it doesn't meet:

| Condition | Reason when it's not met |
|---|---|
| The pack has a case with the scenario's ID. | `required scenario <id> has no case in the specification pack` |
| The case's expected result is settled. A result marked `undetermined` or `disputed` isn't. | `required scenario <id> has no settled expected result (<status>; investigation <name>)` |
| The case's `client` name and version equal an entry in some client's `versions`. | `required scenario <id> targets <name> <version>, which no suite client declares`, or `required scenario <id> names no client release` |

Excluded scenarios don't need a case.

## Results file

A runner writes a JSON object with a `cases` array. Each case has an `id`, an `outcome` of `passed`, `failed`, `skipped`, or `error`, an optional `detail`, and an optional `tests` list naming the tests that ran the scenario, as `<file>::<test>`.

```json
{"cases": [{"id": "product-answers", "outcome": "passed", "tests": ["run.py::test_product_answers"]}, {"id": "out-of-scope", "outcome": "skipped"}]}
```

The report copies each case's `tests` into its scenario entry. The service-build workflow's `prompts` check uses them to confirm that the tests the build named for each implemented scenario ran and passed.

A required scenario passes only when the runners report it once, as `passed`. The check adds a reason when a required scenario fails, is skipped, has an error, has no result, has more than one result, or has an unknown outcome. It also adds a reason for a result whose ID the suite doesn't declare. Results for excluded scenarios appear in the report with their reason and don't count.

### Exchanges

A runner can also write its exchanges: each request a scenario's client sent and the response to it. The check compares them with the exchanges that Azure gave the same client, when the runner's client entry sets `exchanges`. [Run acceptance suites against Azure](../../../docs/run-suites-against-azure.md#the-recording) describes how a recording is made.

A case's `exchanges` is a list. Each entry has a `request` and a `response`:

| Field | Holds |
|---|---|
| `request.method` | The HTTP method. |
| `request.target` | The path and query after the service's address. |
| `response.status` | The status code. |
| `headers`, in both | The headers by name. A runner writes no value for `Authorization`. |
| `body`, in both | The body as text, or `null` when it isn't UTF-8. |
| `length`, in both | The body's length in bytes. |
| `digest`, in both | The SHA-256 of a body that isn't UTF-8, in hexadecimal. Such a body is compared by its length and digest. |

The results object's `replacements` names the values of the run that the exchanges hold, each by the placeholder that stands for it, such as `{"{account}": "blobacceptance"}`. A case can have `replacements` of its own, which replace the run's values of the same placeholders for its exchanges. A runner that starts Azure Double again for each case writes them, because each start has another address.

The check makes each exchange comparable with the suite's `rules` file, in the same way that a run against Azure does before it writes the recording, in [factory/exchanges](../../exchanges/src/lib.rs). It replaces the run's values, longest first. It replaces the value of each header in `redact` with `{redacted}`, leaves out each header in `connection`, and replaces each match of a pattern in `patterns` with its placeholder. A pattern with a `body`, such as `{unique}`, replaces matches in header values only, and only in an exchange whose request or response body holds that placeholder after the other replacements. It is for the digest of content that changes in every run, so that the digest of any other content is compared. It writes the `Content-Length` of a text body as the body's length after these replacements, unless the header doesn't state the length of the body that was received.

The rules also say what a recording may hold, because it is public. `headers` lists each header whose value it may hold, and `fixed` names each value that looks like a secret or an identifier but is the same in every run, with what it is. A run against Azure writes no recording that holds anything else, and a test checks each recording in the repository.

The optional `known` list in the rules names each place where Azure Double answers something else than Azure on purpose, because Azure's answer would be false for it. Each entry has the `part`, which is `response.body` or a header such as `response.headers.etag`, the text that `azure` answers there, the text that `double` must answer in its place, and the `reason`. The recording keeps Azure's answer. A scenario fails when Azure Double answers as Azure does there, or in any third way.

Three more rules are optional. Two are for a client that asks more than once, and one is for a length that an HTTP library decides. A suite's rules file sets each only when its suite needs it:

| Rule | What it does |
|---|---|
| `"repeats": "last"` | Of a request that the client asks again, only the last exchange is kept. A request is asked again when its method, target, body, and header names are those of the request before it, as the runner wrote them. A `GET` always counts: a client that waits for a deletion asks until the answer changes, and how often it asks differs from run to run. Any other request counts only after a `429` or `5xx` answer, so two equal writes stay two exchanges. |
| `"pages": {"items": "value", "next": "nextLink"}` | The pages of one list become one exchange: the first request, and the last answer with the items of every page. `items` and `next` name the members of an answer that hold a page's items and the link to the next page. A service chooses where a page ends, so the pages of two runs differ while the items don't. `unordered` is optional and holds patterns of request targets. The items of a list whose target matches one are compared in the order of their text, for a list that a service orders by identifiers it makes up. A list of more than one page is compared by the status and headers of its last answer only. A page that the client asks for twice ends the join, unless `repeats` is `last`, which keeps the page's last answer and counts it once. A joined or unordered list's answer is written again as its items and its link, so the order of those two members isn't compared. |
| `"bodiless": [204]` | The `Content-Length` of an answer with one of these statuses isn't recorded. HTTP gives such an answer no body. Azure Storage states a length of 0 for it, and the HTTP library of Azure Double leaves the length out, as [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110#section-8.6) tells a server to. The length of every other answer is still compared. |

A passed scenario fails when its exchanges differ from the recorded ones. The check prints each difference, and the scenario's detail gives their number and the first. A difference is another number of exchanges, or a method, target, status, header, or body with another value. A scenario also fails when the recording has no exchanges for it and doesn't list it under `skipped`. Only passed scenarios are compared, and a scenario under `skipped` isn't.

A scenario isn't compared when the recording is of another release of a client than the entry's `versions` states, or when `versions` states none of the recording's clients. It stays passed. The check prints `<scenario>: not compared:` with the reason, and the report gives the reason in the scenario's `not_compared` and counts these scenarios. Nobody has to run tests against Azure. For another release, someone who can, can [record the suite again](../../../docs/run-suites-against-azure.md#the-recording) so that the scenarios are compared. When `versions` states none of the recording's clients, add the client to `versions` in `suite.toml`, which needs no run against Azure.

## Report

The report is one JSON object with these fields:

| Field | Contents |
|---|---|
| `run` | The run ID. Absent when a required scenario doesn't trace, since no run starts. |
| `engine` | The `podman --version` output. Absent when no run starts. |
| `suite`, `product`, `clients` | The suite's name, version, and file, the `--image` value, and each client's declared name, image, and versions. |
| `pack`, `trace` | The specification pack's path, and for each required scenario that has a case, its source, API version, client release, expected result, and evidence level from the validator. |
| `images` | Each image reference and the image ID the check ran. |
| `environment` | What each probe observed: local ports, external connections, the public name lookup, and its findings. With `addresses`, also the suite's `addresses` and `rootless`, which is `true` because the check sets up addresses only on a rootless engine. |
| `runners` | The exit code of each runner whose results the check read. A runner that left no readable results isn't listed; its reason, `<runner> gave no results (exit status <code>): <error>`, gives the exit code. |
| `inventory` | Each container's image ID (`image`), mount destinations (`mounts`), including the product's scratch space, environment variable names, added capabilities (`capabilities`), effective capabilities (`effective`), whether it runs `privileged`, whether its root file system is read-only (`read_only`), whether it can't gain new privileges (`no_new_privileges`), and its time limit in seconds (`timeout`). Values aren't recorded. `image` is text; `capabilities` and `effective` are lists of names; `privileged`, `read_only`, and `no_new_privileges` are `true` or `false`; `timeout` is a number. Each is `null` when the container's record doesn't hold it in that form. |
| `destinations` | Each name the clients looked up, with its record type and the recorder's answer. Lookups the boundary probe made are left out. |
| `required`, `passed`, `failed`, `skipped`, `errors`, `missing`, `excluded` | The scenario counts. Every report has them. When a required scenario doesn't trace, no client runs, so every required scenario counts as missing and the reasons name the trace failures. |
| `not_compared` | The number of required scenarios whose exchanges [weren't compared](#exchanges). Every report has it. These scenarios also count under their outcome. |
| `scenarios` | Each required scenario with its outcome, detail, and the `tests` its runner reported, and each excluded scenario a runner reported, with its exclusion reason in `excluded`. A scenario whose exchanges weren't compared has the reason in `not_compared`. For an observed result, `runner` records the reporting client's name, resolved image ID, and package versions verified in that image. A missing or duplicate required result has no `runner`. |
| `control` | With `--control`, the control run's ID, each required scenario's outcome and detail under control, and the control run's `environment` and `inventory`. `control.environment` contains the probe observations, or `null` if no probe recorded a result. Absent when the control didn't start, or when the product's run already had reasons. |
| `accepted`, `reasons` | The verdict and the reasons for it. |

The service-build workflow's run-acceptance step checks this report against `factory/workflows/schemas/acceptance.schema.json`, which requires `product`, `clients`, the counts, `scenarios`, `accepted`, `reasons`, and `trace`, and allows the other fields. The step also compares each `trace` entry with the locked scenario and reports a defect when its source, client release, API version, or expected result differs, or when a scenario passed without a `trace` entry.

The inventory adds a reason, `<container> mounts <path>`, for any mount other than the product's scratch space: a host path, a named or anonymous volume, or a tmpfs mount at a path the check didn't give one. Podman lists the scratch mounts in the record's `HostConfig.Tmpfs`, not in `Mounts`, so any entry in `Mounts` is a reason, at a scratch path too. The inventory also adds a reason for a variable that gives a client the container engine or host credentials (such as `DOCKER_HOST`, `CONTAINER_HOST`, `DOCKER_CONFIG`, `AZURE_CONFIG_DIR`, `KUBECONFIG`, or `SSH_AUTH_SOCK`), and for any value that names a `.sock` file. It also adds a reason for a privileged container, for any added capability on a container other than the address setup container, for an address setup container whose added or effective capabilities are anything but `CAP_NET_ADMIN`, and for any other container whose effective capabilities include `CAP_NET_ADMIN` or `CAP_SYS_ADMIN`. It adds a reason for an address setup container whose record doesn't show a read-only root file system, no new privileges, and its 30-second limit. Podman writes an empty capability list as `null` or `[]`, and the inventory reports both as `[]`. A record without the added or effective capability list, or whose list isn't a list of names, is a reason, and the inventory reports that list as `null`. So is a record whose privileged flag is missing or isn't a boolean.

## Limits

- The check confirms `versions` with the suite's `version_command`. It trusts that the command reads the installed package metadata.
- The control shows that a test reaches the product, not that it checks every part of the answer. A test that reaches the product but ignores a token's signature passes the control, so a scenario that uses a token checks its signature against the served keys itself, as the [build-the-fake prompt](../../prompts/service-build/build-the-fake.md) requires.
- The pack trace checks that the scenario's target release is declared in the suite. This is separate from the observed `runner` on a result. The coverage matrix credits a release only from the runner of a unique passing, non-excluded result whose ID matches a locked case and whose verified versions include that case's client package at the exact locked version. The row shows the case's client release and runner. It lists the runner's other verified packages as suite dependencies. Otherwise the matrix shows the outcome without attributing packages. It doesn't infer releases from the suite's `clients` list, including for reports that predate `runner`.
- The recorder answers UDP only. A client that looks up names over TCP gets no answer.
- The destinations list names, but not which container looked each one up.
- A connection to an IP address involves no lookup, so it doesn't appear in the destinations. The namespace reaches loopback and the link-local addresses the suite declares; it has no route out.
- A client image that contains its own `/etc/resolv.conf` sends lookups to the server it names. With no network, those lookups fail and aren't recorded.
- Only the product gets scratch space. A client image that declares `VOLUME` gets an anonymous volume, which the inventory reports as a mount, so the check doesn't accept the run, and the volume remains after cleanup.
- The product's scratch space is memory, so a product that writes more to it than the Podman machine's memory allows fails, and nothing it writes there lasts beyond the run.
- For containers other than the address setup container, the inventory names the two capabilities that reach network and mount configuration, `CAP_NET_ADMIN` and `CAP_SYS_ADMIN`, rather than comparing the effective set with Podman's default, which an engine's configuration can change. It doesn't flag another capability an engine's defaults add.
- The inventory reads Podman's container records after the runners finish, so the engine's default capabilities appear in it. It doesn't observe a process that changes its own capabilities during the run, and it rejects a run rather than stopping a capability at launch.
- The digest Podman gives a local build of the tools image names that build on that machine. A suite pinned to it runs only where that image is in the local store, and a change to [tools.rs](src/tools.rs), [link_local.rs](src/link_local.rs), or the [Containerfile](Containerfile) gives the rebuilt image a new digest, so a suite with `addresses` updates its `tools`, and you update `ACCEPTANCE_TOOLS_IMAGE`, after each such change.
- The check uses Podman. When the Podman client can't connect to the engine, as can happen when many commands start at once on a remote machine, the check tries the command again, up to five times.

## Base images

Every `FROM` line in an acceptance-test Containerfile, under [tests/acceptance](../../../tests/acceptance) and in this check's [Containerfile](Containerfile), names its image as `registry/name:tag@sha256:<digest>`. The tag labels the version, and the digest selects the exact build:

```dockerfile
FROM mcr.microsoft.com/dotnet/sdk:10.0.405@sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd
```

The digest fixes the image's bytes, so every build of a commit starts from the same base. The registry shows where the image comes from, and the tag shows its version. A registry can move a tag to a newer build; the pin keeps the build its digest names. The tag `10.0.405` in this example now serves a newer build than `aff8e563...`, and builds still use `aff8e563...`. A `FROM` line may also name an earlier stage or `scratch`. A new or changed Containerfile uses the same form, and its suite's acceptance run shows that the pinned images build and pass.

Microsoft Artifact Registry needs no sign-in, and a manifest request prints the digest in its `Docker-Content-Digest` header. To check an existing pin, request it by digest. The registry answers `200 OK` with the same digest while it still holds that build:

```console
curl -sI -H 'Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json' https://mcr.microsoft.com/v2/dotnet/sdk/manifests/sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd
```

To move to a newer build, request the tag instead, and put the digest it returns in the `FROM` line, changing the tag too when the version changes:

```console
curl -sI -H 'Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json' https://mcr.microsoft.com/v2/dotnet/sdk/manifests/10.0.405
```

Most of these digests name a multi-platform list, not one image. `podman save` writes one platform image and recompresses its layers, so the loaded image has neither the list's digest nor the registry's image digest, and `podman build --pull=never` fails with `image not known`. To build without a registry, move Podman's own image storage instead. On a connected machine, pull each base image by its full reference into a separate storage directory and archive it. From a multi-platform list, a pull stores only one platform's image, so name the platform the offline machine builds for, such as `linux/amd64` or `linux/arm64`:

```console
podman --root ./images --runroot ./images-run pull --platform linux/amd64 mcr.microsoft.com/dotnet/sdk:10.0.405@sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd
podman unshare tar --xattrs --xattrs-include='*' -cf images.tar images
```

On the offline machine, unpack the archive and name the directory as an additional image store when you build, with `--pull=never`, so a missing image fails the build instead of reaching a registry:

```console
podman unshare tar --xattrs --xattrs-include='*' -xf images.tar
podman --storage-opt additionalimagestore=$PWD/images build --pull=never -f <Containerfile> <context>
```

The store keeps the manifests the registry served, so the `FROM` references resolve unchanged. Both machines use the same storage driver, `overlay` by default. The overlay driver marks a directory that a later layer replaces with an extended attribute, so `tar` copies extended attributes in both steps; without them, the lower layers' files reappear in that directory. Without rootless Podman, run the same `tar --xattrs --xattrs-include='*'` commands directly instead of through `podman unshare`.

A build step that restores packages, such as `dotnet restore` or `pip install`, still reads its package source. The suite's guide says where its packages come from.

## Run the tests

The scoring tests and the specification pack tests start no containers, and they run with `cargo test --workspace`. The scoring tests check how the check counts a runner's unknown outcome and a scenario that a runner reports twice. [tests/trace.rs](tests/trace.rs) also checks that a suite with an unknown key, such as `adresses` or `networks`, exits 2 before any container starts. The [refused](tests/refused/main.rs) tests run the check, for a client run and for a replay, with a stand-in `podman` first on `PATH`, which records each command, answers `podman info` as a rootful engine or with no answer, and fails every other command. When Podman does not report `true` for rootless mode, the check exits 2 before it starts a run. A suite with an address outside 169.254.0.0/16, or a tools image not named by an image name and a full digest, exits 2 before any Podman command. So does a suite with `addresses` when `ACCEPTANCE_TOOLS_IMAGE` is unset, isn't a digest reference, or names another image. The [scratch](tests/scratch/main.rs) tests run a whole check with `--control` against a stand-in `podman` that records mounts as Podman does: an image that declares `VOLUME /data` gets an anonymous volume unless the run mounts something there. They check that the product gets scratch space at `/data`, also when the image spells the path `/data/`, that the run is accepted, its control runs, and no volume remains, and that a host path, a named volume, or a tmpfs mount the check didn't make is still refused.

```console
cargo test --locked -p factory-acceptance-check --bin acceptance --test trace --test refused --test scratch
```

The unit tests of the probes, the name recorder, the control listener, and the address parser in [tools.rs](src/tools.rs) and [link_local.rs](src/link_local.rs) also start no containers, and neither does [tests/tools.rs](tests/tools.rs), which runs the tools program on this machine. It starts the control listener on port 0, reads the port the listener prints once it listens, checks that the listener closes each connection on 127.0.0.1 and `::1`, and checks that the holder runs until it's stopped. It doesn't start the address setup, which changes a network namespace; only the engine tests in [tests/acceptance.rs](tests/acceptance.rs) run that, in a disposable namespace:

```console
cargo test --locked -p factory-acceptance-check --bin acceptance-tools --test tools
```

The other tests start real containers, so they need a running Podman engine, the pinned image that the fixtures name, and the tools image built from [Containerfile](Containerfile). They run only with the `engine` feature. [tests/build_image_engine.rs](tests/build_image_engine.rs) also needs the toolchain image that `DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE` names, as shown below. The address tests in [tests/acceptance.rs](tests/acceptance.rs) also need Podman to run rootless, as a suite with `addresses` does, and they read the tools image by digest from `ACCEPTANCE_TOOLS_IMAGE`, which the check also reads as your approval of that image. The commands below read that digest from the image ID the build itself writes with `--iidfile`, so another build under the same tag can't change the image the tests pin.

```bash
podman pull mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
iid="$(mktemp)"
podman build --build-arg-file <(sh xtask/ci/build-args.sh) --iidfile "$iid" -t localhost/acceptance-check-tools -f factory/checks/acceptance/Containerfile factory/checks/acceptance
export ACCEPTANCE_TOOLS_IMAGE="localhost/acceptance-check-tools@$(podman image inspect --format '{{.Digest}}' "$(cat "$iid")")"
cargo test --locked -p factory-acceptance-check --features engine
```

The build image itself, provisioning, the cargo container, and the run's labelled resources, lives in the [factory build image crate](../../build-image/src/lib.rs), which the prompts check also uses to run `cargo xtask coverage`. [tests/build_image.rs](tests/build_image.rs) runs the check with `--build-image` against stand-ins for Podman and for the tools that provisioning runs, from the [shared stand-in engine](../../build-image/tests/support/engine.rs), so it needs neither an engine nor a network. It checks the commands the check gives the engine: the provisioning steps and the sources each reaches, the run's names and labels, the mounts and user of each cargo container, the socket service, the ownership check before each removal, the build cache volume a reuse scope keeps, the rejection of redirected run storage, the check of the toolchain image's layers and `rustc` against the committed pins, and the provisioning log beside the report:

```console
cargo test --locked -p factory-acceptance-check --test build_image
```

[tests/build_image_engine.rs](tests/build_image_engine.rs) runs the check with `--build-image` on a real engine against this worktree, so both cargo commands run in the build image, and checks that the run leaves no resource carrying its own run ID's label, `org.azure.double.acceptance=<id>`, so another run on the same engine doesn't affect the result. It needs the `engine` feature, the pinned images and the tools image the fixtures name, a toolchain image, and a crate source, as [Build image](#build-image) describes. The CI `runtime (acceptance build image)` job runs it with an input cache that it fills first from the public registries:

```bash
cargo xtask input-cache "$PWD/target/double-inputs" crates deny npm system
sh xtask/ci/build-args.sh > build-args
podman build --pull=never --build-arg-file build-args --build-arg INSTALL_CARGO_DENY=false -f .devcontainer/Containerfile -t localhost/double-acceptance-toolchain .devcontainer
podman build --pull=never --build-arg-file build-args -t localhost/acceptance-check-tools -f factory/checks/acceptance/Containerfile factory/checks/acceptance
DOUBLE_INPUT_CACHE="$PWD/target/double-inputs" DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE=localhost/double-acceptance-toolchain cargo test --locked -p factory-acceptance-check --features engine --test build_image_engine
```

The container tests check the network boundary, the inventory, the client versions in each image, the scenario counts, the trace recorded for a passing run, that two concurrent runs leave each other and a third run's resources alone, that a runner whose results can't be read isn't recorded as run, and that the control run accepts only a recorded failure for each required scenario, rejecting a pass or an error, and rejects a control in which no runner gave results. Every run of the check in the container tests, in `tests/acceptance.rs`, `tests/control_run.rs` and `tests/trace.rs`, sets `CONTAINERS_CONF_OVERRIDE` to a containers.conf file that sets the engine's default capabilities, which `tests/support/mod.rs` writes under the test process's ID. Podman loads that file after its other containers.conf files, so the engine host's own default capability setting doesn't change the capabilities the check's containers start with, and no test changes the host's settings. The address setup test doesn't run the check: it starts its own containers with `podman`, and starts each setup container with `--cap-drop all --cap-add NET_ADMIN`, so that container has exactly `NET_ADMIN`. With Podman's defaults, each session's inventory lists every container it started and adds no reason; with `CAP_NET_ADMIN` added to the defaults, the inventory's findings alone reject a run and a replay, and each reason names only the denied capability. Two control run tests run the check with `--control` and stand-ins for `podman` and `cargo` first on its `PATH`, which pass every call to the real programs: in one, the control product's record lists an added capability, and in the other, the control run's cleanup removes everything and then exits 1. Each finding alone rejects the check. The address tests run [addresses.toml](tests/fixtures/addresses.toml) with and without its two addresses, replay demonstrations that call both addresses, check that each tools container started from the approved image's ID, and run the address setup alone in a disposable namespace, as [Link-local addresses](../../../docs/factory/checks/link-local-addresses.md#sample-suite-and-tests) describes. With the `engine` feature, one run on Azure Linux 4 with Rust 1.100.1, on a virtual x86-64 machine with 16 logical CPUs and 15.6 GiB of memory, took about 2 minutes (135.80 seconds) for `tests/acceptance.rs` and about 35 seconds (35.48 seconds) for `tests/trace.rs`. The whole command took 179 seconds, including 8 seconds to compile.

A test in `tests/acceptance.rs` that starts the check without waiting for it holds the check in a guard, `Running`. A test that fails by a panic, such as a failed assertion or a wait that ran out, drops the guard while it unwinds. If the check still runs, the guard kills it. On Linux and macOS the check leads its own process group, and the guard kills every process in the group, which includes each `podman` command the check started and each `cargo xtask run` command. The guard then waits up to 10 seconds for the group to empty, continues even if a process remains, and runs `cargo xtask run cleanup` for the run when the check has printed its run ID. Until the check prints the ID, the guard doesn't know the run and removes nothing. The cleanup's own failure isn't reported.

The guard has three limits:

- A test process that is killed from outside, by Ctrl+C, a timeout, or `kill`, doesn't unwind, so it drops no guard. Its check keeps running and removes what the run owns when it ends.
- On macOS, `podman` is a remote client of the engine in the Podman machine. Killing the client doesn't stop a request the engine has already received. The cleanup removes what the run recorded and what carries the run's label at that time. Whether a resource the engine finishes creating after the cleanup remains isn't verified.
- On Windows the guard kills only the check, so a command the check started keeps running.

`a_failed_test_stops_the_check_and_removes_what_its_run_owns` covers the first paragraph on Linux and macOS. It puts a stand-in `podman` first on the check's `PATH`. The stand-in passes the check's first `podman run` command, which starts the product container, to the real program. It holds the second one, which would start the name recorder, for about a minute without calling the engine, and passes every other call to the real program. Once the stand-in holds that command, the test lists the containers that carry the run's label and then fails on purpose, with a value only that failure carries, so a failure during setup fails the test. It then checks that the list held exactly one container, the product, and that no process is left in the check's group, which a guard that killed only the check would leave. Last it checks that no container carries the run's label, which only the guard's `cargo xtask run cleanup` brings about, and that no network, volume, or image does. The held command never reaches the engine, so the test doesn't cover a request the engine has already received.
