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
  ai-scan        Run AI-Scan on every portal page in each theme; needs Node.js,
                 the portal's npm packages, and PORTAL_BROWSER
  artifact-check Install the release in a clean Azure Linux 4 container with
                 Podman and check the CLI and each listener.
                 --dir <directory>
  bench          Time the startup and requests of an optimized azure-double
                 and the state store's operations, and print a summary.
                 --exe <path> times another build, --samples <count> sets
                 the samples per measurement (default 100)
  ci             Run every check that continuous integration runs, in order,
                 and name each step that fails
  deny           Check dependency licenses, bans, sources, and advisories
                 against deny.toml and print the advisory database commit.
                 --manifest-path <Cargo.toml> checks another manifest
  dev-container-pins [<file>]
                 Check that the version pins in .devcontainer/Containerfile,
                 or in <file>, match the files CI reads them from
  guide-check    Run each command in docs/getting-started.md, or in the given
                 guide, on a fresh Azure Linux 4 machine with Podman, and check
                 its output against the guide
  lint           Run the lint steps of ci, which build no executable and run
                 no test: fmt, clippy, doc, lint-fixtures, lint-map, and deny
  lint-fixtures  Check that Clippy reports exactly the expected lints for each
                 fixture in tests/lint-fixtures
  lint-map [<file>]
                 Check that the guideline-to-lint map in the contribution-review
                 Rust reference, or in <file>, lists exactly the lints in
                 [workspace.lints] and cites no source the review checklist cites
  notices        Write THIRD-PARTY-NOTICES.txt and portal/dist/notices.txt
                 from the portal's notices and the dependency graph.
                 --check fails when either committed file is stale
  package        Build the release installer, archive, and SHA256SUMS in
                 target/package, or in --out-dir <directory>
  portal-assets  Build the static portal in portal/dist. --check builds it
                 and fails naming any file it adds, removes, or changes,
                 leaving portal/dist as it found it either way
  run            Manage one worktree's hermetic run (cargo xtask run for usage)
$ echo "exit $?"
exit 1
```

## cargo xtask ai-scan

This task checks every [portal](portal.md) page in the light, dark, and contrast themes with AI-Scan, the Accessibility Insights command line scanner. It builds `azure-double`, starts the portal on a free loopback port, and runs the portal's `ai-scan.mjs`. It needs Node.js, the portal's npm packages, and `PORTAL_BROWSER` set to a Chromium-based browser such as Microsoft Edge. The [portal README](../portal/README.md#check-accessibility-with-ai-scan) describes the report it writes and the review it leaves for a person.

The task prints the AI-Scan and axe-core versions and one line per page and theme. Each line counts the page's failures and names the rules that AI-Scan couldn't decide and that need manual review. When every page passes, the task exits with status 0. This run is shortened in the build output and between the first and last page:

```console
$ cargo xtask ai-scan
...
     Running `target/debug/xtask ai-scan`
...
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 9.24s
AI-Scan 3.5.0 with axe-core 4.11.3
light /: 0 failures; needs review: color-contrast
...
high contrast /index.html: 0 failures; needs review: color-contrast
$ echo "exit $?"
exit 0
```

When a page has a failure, a page can't be opened, or AI-Scan reports an error, the task prints `AI-Scan check failed:` and exits with status 1.

The portal's scanner tests serve local fixtures with an image that has no alternative text and a page that returns an HTTP error. They require the `image-alt` violation in every theme and status 1 from the same summary check the command uses. A separate test starts `node ai-scan.mjs` with a missing browser and requires its process to exit with status 1 and record scanner errors.

## cargo xtask artifact-check

This task checks a release the way a user installs it. It runs the pinned Azure Linux 4 core image unchanged in a container with no network, no source tree, no compiler, no `tar` or `gzip`, and no container-engine socket, and adds a `dev` account with the home directory a new account gets. It copies in the files that [cargo xtask package](#cargo-xtask-package) wrote, installs them as the [install section of the CLI guide](cli.md#install-the-cli) describes, and checks the installed CLI and every listener that `azure-double start` runs. [xtask/src/artifact_check.rs](../xtask/src/artifact_check.rs) holds the image digest and the checks.

The task reads the files from `target/package`, or from the directory after `--dir`. It first checks each file's SHA-256 against `SHA256SUMS`, and stops before it creates a container when one doesn't match. It runs Podman from `PATH`, and stops before it reads the files when Podman isn't there. It pulls the image by digest only when Podman doesn't have it.

Each check prints `ok <check>` or `FAILED <check>: <reason>`. The task runs every check even after one fails, and exits with status 1 when any check fails.

| Check | What it checks |
|---|---|
| `environment` | The checks run as `dev`, with only the loopback network interface, no compiler, `tar`, or `gzip`, no Unix socket under `/run`, and no `azure-double` installed |
| `archive` | `sha256sum --check --strict SHA256SUMS` passes in the container |
| `install-refused` | With `~/.local/bin` not on `PATH`, the installer exits with status 1, names the directory, and installs nothing |
| `install` | In one login shell, `sh <installer>` installs into `~/.local`, then `azure-double --version` runs from `~/.local/bin` with no other step |
| `install-damaged` | The installer run from standard input, and the installer without its last 100 bytes, each exit with status 1, say why, and leave the installed `azure-double` byte for byte as it was |
| `install-root` | As root, the installer installs into `/usr/local`, and `azure-double` runs from `/usr/local/bin` |
| `version`, `help`, `unknown-command` | `--version`, `--help`, and an unknown command print what the [CLI guide](cli.md) documents and exit with status 0, 0, and 2 |
| `headless` | With standard input closed and no terminal, the CLI exits within 5 seconds and writes no ANSI escape codes, also with `NO_COLOR=1` |
| `portal` | `azure-double portal start --port 0` serves the portal page on `127.0.0.1` only and exits with status 0 after SIGINT |
| `start` | `azure-double start --output json` advertises the portal at `127.0.0.1` and the four services at `localhost`, and each advertised endpoint answers as the [CLI guide](cli.md#start-azure-double) documents. The portal serves its page, `/api/status`, and `/notices.txt` with the installed notices. Each service answers a path that no provider serves with the `501` `NotImplemented` error that the [provider guide](providers.md#matching-order) documents. Every listener binds to `127.0.0.1` only, and the command exits with status 0 after SIGINT |

The `start` check also prints `cold-start-ms <milliseconds>`: the time from launching `azure-double start` to its readiness line, which it prints once every listener accepts connections. The number is a measurement, and no check compares it with a limit.

The task records its container in `target/hermetic/<run>/manifest.json` before creating it, labels it `org.azure.double.run=<run>`, and removes exactly that container when the checks end, whether they pass or fail. It never removes the image. `cargo xtask ci` doesn't run this task, since a CI step needs no container engine.

```console
$ cargo xtask artifact-check
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.04s
     Running `target/debug/xtask artifact-check`
run e2b2afa8f556a6bf
engine podman
image mcr.microsoft.com/azurelinux/core@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5
sha256 ff6026cfbf665845922fa8454e905cd409766c762d82b18973656cc5ca452ca7  azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh
sha256 56bae951bef2d572015cddb85a861f98f72449a8981cca079e6cbb8c2b041962  azure-double-0.1.0-x86_64-unknown-linux-gnu.tar.gz
ok environment
ok archive
ok install-refused
ok install
ok install-damaged
ok install-root
ok version
ok help
ok unknown-command
ok headless
ok portal
cold-start-ms 21
ok start
$ echo "exit $?"
exit 0
```

The [artifact tests](../xtask/tests/artifact.rs) build a release and run this task with Podman, and fail when Podman isn't on `PATH`. They build only with the `engine` feature of `xtask`:

```shell
cargo test --locked -p xtask --features engine --test artifact
```

## cargo xtask bench

This task measures how fast Azure Double starts, answers requests, and changes its state, for the [Fast](design/principles.md#p10-fast) principle. It builds `azure-double` with the release profile, the build that ships, then takes each measurement the number of times `--samples` sets, 100 by default. It prints one row per measurement with the median, the 90th percentile, the minimum, and the maximum. The task only reports: it exits with status 1 when a measurement can't be taken, such as when the executable doesn't start or a request gets an unexpected status, and never because a measurement is slow.

| Measurement | What it times |
|---|---|
| `startup: ready line` | Starting `azure-double start --output json` with each default listener's port set to `0`, until it prints its ready line |
| `startup: first response` | The same start, until the portal answers `GET /api/status` |
| `request: portal status` | `GET /api/status` on the portal, which answers 200 |
| `request: authority OpenID configuration` | `GET /<tenant>/v2.0/.well-known/openid-configuration` on the authority for a fictional tenant the task imports first, which answers 200 |
| `request: authority signing keys` | `GET /<tenant>/discovery/v2.0/keys` on the authority for that tenant, whose signing key already exists, which answers 200 |
| `request: Graph without a token` | `GET /v1.0/users` on Microsoft Graph without a token, which answers 401 |
| `request: Key Vault without a token` | `GET /secrets/sample-secret?api-version=7.5` on Key Vault without a token, which answers 401 |
| `request: Resource Manager without a route` | `GET /` on Azure Resource Manager, which no provider routes, so it answers 501 |
| `request: authority signing keys, first for a tenant` | The first `GET /<tenant>/discovery/v2.0/keys` for a fictional tenant the task imports just before it, which creates the tenant's signing key |
| `store: put` | One write to the [state store](design/state-store.md) holding 1,000 entries of 1 KiB |
| `store: get` | One read from that store |
| `store: snapshot` | Taking a snapshot of that store |
| `store: restore after one write` | Restoring that snapshot after one write |
| `store: reset` | Emptying the store of its 1,000 entries |

Each request opens a new connection on loopback and sends `Connection: close`, and the task checks its status, so a row never times an error the request wasn't meant to get. A request that gets no complete response in 10 seconds fails the task. The startup rows start a new process for each sample. The request rows share one running process, which takes one sample of each request in turn, so warming up the process affects each row alike. Before the first sample, the task requests the tenant's signing keys once without timing it, so the `request: authority signing keys` row never includes creating the key. The last request row runs in a process of its own and imports a new tenant before each sample. The store rows come from the `store` benchmark in [crates/azure-double-state/benches/store.rs](../crates/azure-double-state/benches/store.rs), which `cargo bench --no-run` builds with optimizations and the task then runs itself, and use the entry count and size the [state-store design](design/state-store.md) measured. The task fails unless that benchmark prints each of its five rows once per sample. The task ends the processes it starts on every way out, also when it fails.

To time another build, such as one from another branch, pass its executable with `--exe <path>`. Only the startup and request rows follow `--exe`. The store rows always come from the checkout the task runs in, whose store benchmark the task still builds. To compare the store rows of two revisions, run the task in a checkout of each.

A run without `--exe`, in an Azure Linux 4 container, found both builds current and took about 9 seconds. A first run also compiles them:

```console
$ cargo xtask bench
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.02s
     Running `target/debug/xtask bench`
    Finished `release` profile [optimized] target(s) in 0.03s
    Finished `bench` profile [optimized] target(s) in 0.03s
benchmark                                            samples     median        p90        min        max
startup: ready line                                      100   469.9 µs   528.9 µs   408.8 µs   966.9 µs
startup: first response                                  100   539.2 µs   618.3 µs   456.2 µs    1.05 ms
request: portal status                                   100    28.6 µs    52.4 µs    25.7 µs   112.0 µs
request: authority OpenID configuration                  100    50.9 µs    88.2 µs    40.0 µs   153.0 µs
request: authority signing keys                          100    45.3 µs    64.3 µs    38.1 µs   541.7 µs
request: Graph without a token                           100    46.2 µs    88.7 µs    39.4 µs   159.6 µs
request: Key Vault without a token                       100    46.2 µs    86.2 µs    39.6 µs   189.4 µs
request: Resource Manager without a route                100    29.3 µs    55.9 µs    26.2 µs    76.1 µs
request: authority signing keys, first for a tenant      100   72.24 ms  143.97 ms   20.09 ms  327.91 ms
store: put                                               100    12.9 µs    13.4 µs    12.2 µs    21.0 µs
store: get                                               100     209 ns     459 ns     125 ns     625 ns
store: snapshot                                          100      41 ns      42 ns       0 ns     333 ns
store: restore after one write                           100     6.7 µs     8.1 µs     6.0 µs     8.6 µs
store: reset                                             100    52.1 µs    70.5 µs    44.5 µs    90.5 µs
$ echo "exit $?"
exit 0
```

Timings depend on the machine and on what else it runs. To compare two changes, run the task for each on the same idle machine, one after the other, and compare the medians. A difference smaller than the spread between the minimum and the 90th percentile doesn't show a change. Continuous integration doesn't run this task, because shared runners vary too much for their timings to compare.

The task's argument tests run with the other `xtask` tests. The tests that run the task end to end against a debug build run only with the `bench` feature. One checks the 14 rows. The other reads the request log of the `azure-double` it times and checks that the tenant's signing keys were requested once, with status 200, before the first timed round: `cargo test --locked -p xtask --features bench --test bench`.

## cargo xtask ci

This task runs the standard CI suite, the checks listed in `STEPS` in [xtask/src/ci.rs](../xtask/src/ci.rs), in that order. The [CI workflow](../.github/workflows/ci.yml) runs the same task, so a local run checks what continuous integration checks. To add a check, add a step to `STEPS`. A CI step must run offline, need no container engine, and give the same result on each run. Set the step's `lint` field to `true` only when the step builds no executable, runs no test, and needs neither Node.js nor the portal's packages, because [cargo xtask lint](#cargo-xtask-lint) then runs it too.

The `portal-assets` step needs Node.js on `PATH` and the portal's locked packages installed first: run `npm ci --prefix portal` (or follow the [portal README](../portal/README.md#build-and-open-the-portal)) before the first `cargo xtask ci` run. When Node.js or `portal/node_modules` is missing, that step fails naming the missing prerequisite instead of being skipped.

Every step runs with `CARGO_BUILD_WARNINGS=deny`, so a compiler, Clippy, or rustdoc warning fails its step. The task runs every step even after one fails, so one run reports every failure. Before each step, it prints `==> <step>: <command>`. After the step's own output, it prints `ok <step>`, or `FAILED <step>: <exit status>`. To run one step alone, run the command it prints.

The suite includes both `portal-assets` and `notices`. When all ten steps pass, the task exits with status 0. This output is shortened after the first step and before the summary:

```console
$ cargo xtask ci
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask ci`
==> fmt: cargo fmt --all -- --check
ok fmt
...
==> deny: cargo xtask deny
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask deny`
Advisory database commit: 9af89d8dc6de67777f9d58b78106c8add835ea2b
advisories ok, bans ok, licenses ok, sources ok
ok deny
==> portal-assets: cargo xtask portal-assets --check
ok portal-assets
...
$ echo "exit $?"
exit 0
```

When a step fails, the task still runs the rest, names each failed step on its last line, and exits with status 1. This run follows a change that adds a second space before `->` in `xtask/src/main.rs`, and it is shortened inside the formatting diff and after the failed step:

```console
$ cargo xtask ci
   Compiling xtask v0.1.0 (/tmp/work/xtask)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.38s
     Running `target/debug/xtask ci`
==> fmt: cargo fmt --all -- --check
Diff in /tmp/work/xtask/src/main.rs:27:
...
-fn main()  -> ExitCode {
+fn main() -> ExitCode {
     let mut args = env::args_os().skip(1);
     let task = args.next();
     let result = match task.as_ref().and_then(|task| task.to_str()) {
FAILED fmt: exit status: 1
...
==> deny: cargo xtask deny
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask deny`
Advisory database commit: 9af89d8dc6de67777f9d58b78106c8add835ea2b
advisories ok, bans ok, licenses ok, sources ok
ok deny
...
$ echo "exit $?"
exit 1
```

The suite doesn't run the real-engine lane, because the `hermetic_engine` test target needs Podman and the `engine` feature. The `clippy` step uses `--all-features`, so it still lints that target. The [hermetic runs page](hermetic-runs.md#check-cleanup-scope-with-podman) shows how to run the lane.

To run the same checks inside an isolated container, use `cargo xtask ci --runtime podman`. It provisions the pinned image and dependencies before running the check list without network access or host mounts. The [isolated workspace checks](hermetic-runs.md#isolated-workspace-checks) section describes this command.
## cargo xtask deny

This task checks every crate in `Cargo.lock` against the [dependency policy](dependency-policy.md) in [deny.toml](../deny.toml). To check another manifest against the same policy, add `--manifest-path <path to Cargo.toml>` after `deny`. The policy page shows its output and the tests that cover it.

## cargo xtask dev-container-pins

The [dev container's Containerfile](../.devcontainer/Containerfile) repeats five pins, because a Containerfile can't read its base image or build arguments from another file. This task compares each copy with its source. The `FROM` image must match [xtask/ci/azure-linux-image](../xtask/ci/azure-linux-image), `RUST_TOOLCHAIN` must match `channel` in [rust-toolchain.toml](../rust-toolchain.toml), and `RUSTUP_VERSION`, `RUSTUP_SHA256`, and `CARGO_DENY_VERSION` must match the variables of the same names in the [CI workflow](../.github/workflows/ci.yml). To check an edited copy of the Containerfile, pass its path: `cargo xtask dev-container-pins <file>`.

When every pin matches, the task prints one `ok:` line with the number of pins and exits with status 0. Otherwise it prints one line for each pin that is missing or differs, naming the pin and both values, and exits with status 1. The `dev_container` tests run the task on the workspace's Containerfile, so a mismatch also fails the `test` step of `cargo xtask ci`.

## cargo xtask guide-check

This task runs the commands in a guide the way a reader runs them, and fails when a command fails or prints other output than the guide shows, so the guide can't drift from the product. Without an argument, it checks the [getting-started guide](getting-started.md). To check another guide, give its path relative to the repository root. The task needs Podman, so `cargo xtask ci` doesn't run it.

The task reads each fenced block whose info string has the word `runnable` after the language. Such a block holds one command, without a `$ ` prompt, so a reader can copy the block as it is, and a line that ends with `\` continues the command on the next line. A block whose info string is `console output`, right after it, holds the output that the guide shows. A `...` line stands for any number of lines, as in shortened output, and `[..]` within a line stands for any text, such as a time that differs on every run. Every other line and character must match exactly. A command without an output block must print nothing. Every command must exit with status 0. The task stops at the first command that fails, because later steps build on earlier ones.

A block may be indented, as it is in a numbered step. The task then reads each line of the block without the fence's indentation, as Markdown does. A guide must have at least one `runnable` block, so a guide whose blocks the task can't read fails instead of passing without running anything.

This guide step passes when `azure-double --version` prints exactly `azure-double 0.1.0`:

````markdown
```bash runnable
azure-double --version
```

```console output
azure-double 0.1.0
```
````

One more word in the info string chooses where a block's command runs:

| Word | Where the command runs |
|---|---|
| None | On the *machine*: a container of the pinned Azure Linux 4 core image with no network. The commands run as a `dev` account, with the home directory a new account gets, in one Bash login shell that starts in `/home/dev/double`, the folder where a reader keeps the repository. Variables and the working directory carry over from block to block, as in a terminal. |
| `build` | On this computer, in the repository root, in one Bash shell without `CARGO_TARGET_DIR`. With `copy=<directory>`, the task then copies each file in that directory to the same directory under the machine's `/home/dev/double`. |
| `azure-cli` | In a container of the pinned Azure CLI image that shares the machine's network, so `127.0.0.1` reaches the same listeners. |
| `background` | On the machine, for one command that keeps running, such as `azure-double start`. Its output block is required. The task waits about 30 seconds at most for the command to print that output, then runs the next blocks, as a reader does in a second terminal. Before the next `background` block, and after the last block, it sends SIGINT, as Ctrl+C does, and expects exit status 0. |

A block with `file=<name>` and no other word in its info string, such as `json file=seed.json`, is written to that file in the machine's `/home/dev/double`. A block with the word `windows`, such as `powershell windows`, holds a command for Windows: the task doesn't run it, prints `skip` with its guide line, and accepts an output block after it. The task doesn't act on a block with only a language, and such a block has no output block. Every other word must be one this section names, and a block with words after its language must have `runnable`, `file=`, or `windows`. The task stops with an error otherwise, so a misspelled word, such as `bash runable`, can't skip a check. GitHub reads only the first word of an info string, so the other words don't change how the page looks.

The containers belong to a [hermetic run](hermetic-runs.md), and the task removes them when it finishes, whether or not the guide passes. It prints the run ID first; if the task is interrupted, `cargo xtask run --runtime podman cleanup <ID>` removes them, as [Recover after interruption](hermetic-runs.md#recover-after-interruption) describes. The task pulls each image by digest only when Podman doesn't have it. [xtask/src/guide_check.rs](../xtask/src/guide_check.rs) holds both image digests.

The task prints `ok` with the guide line of each command it runs and each file it writes, and `skip` with the guide line of each `windows` block. When every command passes, it exits with status 0. This run is shortened after the start:

```console
$ cargo xtask guide-check
   Compiling xtask v0.1.0 (/work/xtask)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.51s
     Running `target/debug/xtask guide-check`
run 1f92008dc8753ba3-aa7ea2835cae9f9e
guide docs/getting-started.md
image mcr.microsoft.com/azurelinux/core:4-2026120601@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5
ok docs/getting-started.md:108 $ cargo xtask package
ok copy target/package: SHA256SUMS azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh azure-double-0.1.0-x86_64-unknown-linux-gnu.tar.gz
ok docs/getting-started.md:122 $ sh target/package/azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh
skip docs/getting-started.md:136 windows
ok docs/getting-started.md:151 $ azure-double --version
ok docs/getting-started.md:163 $ azure-double start (running)
...
ok docs/getting-started.md:163 stopped with status 0
```

When a command fails, or prints other output than the guide shows, the task prints `FAILED`, the guide line, and the reason, removes the containers, and exits with status 1. In this run, a copy of the guide shows the version `"2"` for the Testers group, but the group has version `"3"`:

```console
$ cargo xtask guide-check docs/guide-mismatch.md
...
ok docs/guide-mismatch.md:290 $ azure-double tenant import --document seed.json
FAILED docs/guide-mismatch.md:314 $ azure-double tenant resource list --tenant 975b7a10-c962-476d-89ce-5bbafa8c8941 --collection groups: the guide shows
    ID                                    DISPLAY-NAME  ETAG
    902b6599-9375-4980-b410-a52ae1d34de9  Testers       "2"
but the command printed
    ID                                    DISPLAY-NAME  ETAG
    902b6599-9375-4980-b410-a52ae1d34de9  Testers       "3"
```
## cargo xtask lint

This task runs the lint steps of the [standard CI suite](#cargo-xtask-ci): `fmt`, `clippy`, `doc`, `lint-fixtures`, `lint-map`, and `deny`, in that order. A step is a lint step when its entry in `STEPS` in [xtask/src/ci.rs](../xtask/src/ci.rs) sets `lint` to `true`. The lint steps build no executable, run no test, and need neither Node.js nor the portal's packages, so the task finishes sooner than `cargo xtask ci`. Use it for a quick check while editing. It doesn't replace `cargo xtask ci` before a commit, because it skips the build, the tests, and the `portal-assets` and `notices` steps.

The task runs each step with the command that `cargo xtask ci` runs and prints the same lines before and after it. It runs every step even after one fails. When all six steps pass, the last line is `all 6 steps passed` and the task exits with status 0. When a step fails, the last line names each failed step and the task exits with status 1. The task takes no arguments.

The [CI workflow](../.github/workflows/ci.yml) runs this task in its own job, at the same time as the job that runs `cargo xtask ci`. Neither job waits for the other, so the lint job reports a formatting, Clippy, rustdoc, or dependency-policy failure without waiting for the whole suite.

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

## cargo xtask lint-map

The [Rust conventions reference](../.github/skills/contribution-review/references/rust-conventions.md#lints-that-decide-a-convention) maps each review guideline that a lint decides to the lints that decide it. This task checks that map against `[workspace.lints]` in [Cargo.toml](../Cargo.toml). It fails, naming the lint, when the map omits a configured lint or lists one the workspace doesn't configure. It also fails, naming the source, when a link in the Source column of the reference's review checklist also appears in the Source column of the map, because the checklist covers only the conventions that no lint decides. The check reads no other checklist column. To check an edited copy of the reference, pass its path: `cargo xtask lint-map <file>`.

When the map matches, the task prints one `ok:` line with the number of configured lints and exits with status 0. Otherwise it prints one line for each finding and exits with status 1.

## cargo xtask notices

This task writes [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt), which a release carries, and the same text to `portal/dist/notices.txt`, which the executable embeds. The text starts with the notices of the portal's web assets from [portal/THIRD-PARTY-NOTICES.txt](../portal/THIRD-PARTY-NOTICES.txt), then lists the license and notice texts of every Rust crate a release ships, read from the dependency graph. Run it after any change to `Cargo.lock` or to the portal's notices, and commit both files. With `--check`, the task leaves both notices files unchanged and fails when either file differs from what it would write, naming the file and each crate entry that was added, removed, or changed. `cargo xtask ci` runs the check. The [dependency policy](dependency-policy.md#release-notices) says which crates the file lists and what to do when a crate ships no license text. Add `--manifest-path <path to Cargo.toml>` to write or check the notices of another workspace.

Before generating or checking the notices, the task runs `cargo fetch --locked` on the selected manifest. Cargo uses its configured package sources and offline setting. A fresh cache can download the locked dependencies when network access is enabled; an offline run needs those dependencies cached first. The task then reads the graph with `cargo metadata` and `cargo tree`, both with `--locked` and `--offline`. `--check` leaves both notices files unchanged; fetching can populate Cargo's cache.

The [notices tests](../xtask/tests/notices.rs) run the built task against isolated fixture workspaces. Eleven tests cover the shipped crate set, declared `license-file`, byte-stable output, stale or missing files, and overrides. A twelfth creates a local Git dependency and starts both generation and checking with an empty Cargo home. Its fetch reads only that repository on disk, so the test needs no network.

```console
$ cargo xtask notices
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask notices`
Wrote THIRD-PARTY-NOTICES.txt and portal/dist/notices.txt: 23 Rust crates listed.
```

## cargo xtask package

This task builds the release of `azure-double` for `x86_64-unknown-linux-gnu`, the package and target that [xtask/src/release.rs](../xtask/src/release.rs) names, and writes three files to `target/package`, or to the directory after `--out-dir`: the installer, the `tar.gz` archive, and `SHA256SUMS`. The [install section of the CLI guide](cli.md#install-the-cli) describes the files and how to install them. [xtask/src/package.rs](../xtask/src/package.rs) writes them.

The task runs in this order: it fetches the workspace's locked dependencies with `cargo fetch --locked`, reads the notices, offline, from the dependency graph that fetch just populated, and only then builds the release. Fetching first means the task works on a fresh checkout whose Cargo cache holds none of the workspace's crates yet, since [cargo xtask notices](#cargo-xtask-notices) reads `cargo metadata` and `cargo tree` with `--offline` and fails without a populated cache.

The release ships `LICENSE.TXT` as `LICENSE`, and the text that [cargo xtask notices](#cargo-xtask-notices) writes as `THIRD-PARTY-NOTICES.txt`, with LF line endings. The task stops before the build when the committed notices are stale. Every archive entry is owned by root with time 0, so building the same commit again gives the same bytes. The task prints `SHA256SUMS`, then the output directory:

```console
$ cargo xtask package --out-dir target/package
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.74s
     Running `target/debug/xtask package --out-dir target/package`
    Finished `release` profile [optimized] target(s) in 13.98s
ff6026cfbf665845922fa8454e905cd409766c762d82b18973656cc5ca452ca7  azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh
56bae951bef2d572015cddb85a861f98f72449a8981cca079e6cbb8c2b041962  azure-double-0.1.0-x86_64-unknown-linux-gnu.tar.gz
target/package
```

## cargo xtask portal-assets

This task builds the static [portal](portal.md) into `portal/dist`. It runs the portal's `build.mjs` with Node.js, so install the portal's packages first, as the [portal README](../portal/README.md#build-and-open-the-portal) describes. [`cargo xtask ci`](#cargo-xtask-ci) and `cargo test -p xtask` both need Node.js on `PATH` and `portal/node_modules` installed (run `npm ci --prefix portal` first); when either is missing, the task and its tests fail with a message naming the missing prerequisite instead of skipping. When the build fails for another reason, the task prints `portal asset build failed:` and the build's exit status, and exits with status 1.

Most of the [portal asset tests](../xtask/tests/portal_assets.rs) need Node.js and `portal/node_modules` installed, and check `--check` against the real build: it passes on the committed `portal/dist`, fails and leaves a CRLF-converted or corrupted file untouched when one is stale, then passes again once the original content is restored. They run the real build against a throwaway copy of `portal/dist` (set with the `XTASK_PORTAL_DIST` environment variable the task reads), so a killed test run can't corrupt the real `portal/dist`. The two missing-prerequisite tests point the task at a stand-in `portal` directory (`XTASK_PORTAL_DIR`) instead, so neither needs the real checkout: one stand-in has an empty `node_modules`, proving the missing-Node.js message without Node.js installed; the other has no `node_modules` at all, proving the missing-`node_modules` message. The failed-build test hard-links the built task runner as `node`, which rejects `build.mjs`. No test opens that executable for writing while tests launch commands in parallel.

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

`--check` rebuilds `portal/dist` the same way, then compares the result byte-for-byte with what was there before the build. `portal/dist` is marked `-text` in [.gitattributes](../.gitattributes) and embedded verbatim at compile time, so even a line-ending-only difference (such as one a tool reintroduces on a Windows checkout) counts as stale. It restores what was there before the build either way, writing back only the files that actually changed so an unchanged file keeps its original mtime, and it never leaves `portal/dist` changed. It fails and names every file the build adds, removes, or writes differently, telling you to run `cargo xtask portal-assets` and commit the result. [`cargo xtask ci`](#cargo-xtask-ci) runs `cargo xtask portal-assets --check` as its `portal-assets` step, so a stale `portal/dist` fails continuous integration.

```console
$ cargo xtask portal-assets --check
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.02s
     Running `target/debug/xtask portal-assets --check`
portal/dist is stale; building the portal sources now produces different output for: shell.css (the build writes different content). Run `cargo xtask portal-assets` and commit portal/dist.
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
