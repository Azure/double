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
  ci             Run every check that continuous integration runs, in order,
                 and name each step that fails
  deny           Check dependency licenses, bans, sources, and advisories
                 against deny.toml and print the advisory database commit.
                 --manifest-path <Cargo.toml> checks another manifest
  guide-check    Run each command in docs/getting-started.md, or in the given
                 guide, on a fresh Azure Linux 4 machine with Podman, and check
                 its output against the guide
  lint-fixtures  Check that Clippy reports exactly the expected lints for each
                 fixture in tests/lint-fixtures
  notices        Write THIRD-PARTY-NOTICES.txt and portal/dist/notices.txt
                 from the portal's notices and the dependency graph.
                 --check fails when either committed file is stale
  package        Build the release installer, archive, and SHA256SUMS in
                 target/package, or in --out-dir <directory>
  portal-assets  Build the static portal in portal/dist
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

## cargo xtask artifact-check

This task checks a release the way a user installs it. It runs the pinned Azure Linux 4 core image unchanged in a container with no network, no source tree, no compiler, no `tar` or `gzip`, and no container-engine socket, and adds a `dev` account with the home directory a new account gets. The container keeps ports below 1024 for privileged programs, as a host does: the task sets `net.ipv4.ip_unprivileged_port_start` to 1024, so an engine setting that lowers it can't hide whether the port permission works. It copies in the files that [cargo xtask package](#cargo-xtask-package) wrote, installs them as the [install section of the CLI guide](cli.md#install-the-cli) describes, and checks the installed CLI and every listener that `azure-double start` runs. [xtask/src/artifact_check.rs](../xtask/src/artifact_check.rs) holds the image digest and the checks.

The task reads the files from `target/package`, or from the directory after `--dir`. It first checks each file's SHA-256 against `SHA256SUMS`, and stops before it creates a container when one doesn't match. It runs Podman from `PATH`, and stops before it reads the files when Podman isn't there. It pulls the image by digest only when Podman doesn't have it.

Each check prints `ok <check>` or `FAILED <check>: <reason>`. The task runs every check even after one fails, and exits with status 1 when any check fails. The checks `install-declined`, `install-root-accepted`, `install-root-again`, `install-root-upgrade-kept`, `install-root-set-up`, `install-root-unused-names`, and `install-root-no-names` run the installer at a terminal, as a person does. The task starts two containers for a run and runs the checks in order, each in one of them, so most checks begin where the check before them in the same container ended. Three checks, `install-root-set-up`, `install-root-unused-names`, and `install-root-yes-unused-names`, run in the second container, where every program may listen on port 443, as Docker's default settings allow, and the others run in the first. The checks that need name resolution in place before they start, `install-root-upgrade-kept`, `install-root-unused-names`, and `install-root-yes-unused-names`, set it up themselves: each puts `/etc/hosts` back as the container started and installs as root with `--name-resolution yes`.

| Check | What it checks |
|---|---|
| `environment` | The checks run as `dev`, with only the loopback network interface, no compiler, `tar`, `gzip`, or `sudo`, no Unix socket under `/run`, no `azure-double` installed, and ports below 1024 kept for privileged programs |
| `archive` | `sha256sum --check --strict SHA256SUMS` passes in the container |
| `install-refused` | With `~/.local/bin` not on `PATH`, the installer exits with status 1, names the directory, and installs nothing |
| `install-usage` | A wrong option, a repeated `--name-resolution`, or `--uninstall` with another option exits with status 2, says that nothing changed, ends with the usage line, and installs nothing; `--help` shows the options and exits with status 0 |
| `install` | In one login shell, `sh <installer>` installs into `~/.local`, then `azure-double --version` runs from `~/.local/bin` with no other step. Without a terminal, the installer asks nothing, prints only the command for later after the `Installed` line, and leaves `/etc/hosts` and the program's file capabilities as they were |
| `install-declined` | On a terminal, as `dev` without `sudo`, the installer doesn't ask and prints the command to run as root. As root, it shows the entries for `management.azure.com`, `login.microsoftonline.com`, and `graph.microsoft.com` and the port permission, warns that the real Azure endpoints at those names become unreachable, and asks, without the sentence that tells a person who runs `hosts show` to run `hosts apply`; answering `n` prints only the command for later and changes nothing else |
| `install-yes-refused` | `--name-resolution yes` as `dev` without `sudo` installs a working CLI, exits with status 1, says that `sudo` isn't installed, names the command to run as root, and changes nothing else |
| `install-damaged` | The installer run from standard input, and the installer without its last 100 bytes, each exit with status 1, say why, and leave the installed `azure-double` byte for byte as it was |
| `install-root` | As root, the installer installs into `/usr/local`, and `azure-double` runs from `/usr/local/bin`. Without a terminal, it prints only the command for later and changes nothing else |
| `install-root-unpermitted` | As root without `CAP_SETFCAP`, the capability that changes a file's capabilities, `--name-resolution yes` can't give the port permission, so it leaves `/etc/hosts` and the program as they were, exits with status `1`, and names the commands that undo any part of the change and that make it later |
| `install-root-accepted` | As root on a terminal, answering `y` writes the block to `/etc/hosts`, gives `/usr/local/bin/azure-double` the permission `cap_net_bind_service=ep`, and ends with the command that undoes it |
| `install-root-yes` | As root, `--name-resolution yes` installs again, which replaces the program and its permission, gives the permission back, and leaves one block |
| `install-root-again` | As root on a terminal, installing again with the block in place shows its entries as kept and the port permission as added, because the new program file doesn't have it, and asks; answering `y` gives the permission back and leaves one block |
| `install-root-upgrade-kept` | As root, with name resolution set up and the port permission on the program, installing again doesn't take the permission away when it doesn't give it back. Answering `n` on a terminal puts back the program that was installed; `--name-resolution no`, and no option without a terminal, install nothing. Each exits with status `1`, says why and how to upgrade, and leaves the same program file, with the permission, the block, and no file set aside, so `dev` can then start `azure-double` with a listener on port 443. Answering `n` does the same where the program is a symbolic link to the file with the permission: the link and that file stay as they were |
| `install-root-set-up` | In the second container, `--name-resolution yes` as root writes only the block, since the program needs no port permission. Installing again on a terminal then doesn't ask: it says that name resolution is already set up, names the command that undoes it, and still prints the warning for a line outside the block that maps a name elsewhere |
| `install-root-unused-names` | In the second container, with the block that the check sets up in place, while `dev` runs `azure-double start` with its default listeners, which name no host, installing again as root on a terminal doesn't ask, because `hosts apply` would only take entries out: it says that name resolution needs nothing added, lists the entries that instance doesn't use, names the command that undoes the setup, and leaves `/etc/hosts` byte for byte as it was, with the block |
| `install-root-yes-unused-names` | The same, with `--name-resolution yes`: the installer doesn't run `hosts apply`, says that name resolution needs nothing added, lists the entries, exits with status 0, and leaves `/etc/hosts` byte for byte as it was, with the block |
| `version`, `help`, `unknown-command` | `--version`, `--help`, and an unknown command print what the [CLI guide](cli.md) documents and exit with status 0, 0, and 2 |
| `headless` | With standard input closed and no terminal, the CLI exits within 5 seconds and writes no ANSI escape codes, also with `NO_COLOR=1` |
| `portal` | `azure-double portal start --port 0` serves the portal page on `127.0.0.1` only and exits with status 0 after SIGINT |
| `start` | `azure-double start --output json` reports the five default endpoints and each one answers as the [CLI guide](cli.md#start-azure-double) documents: the portal serves its page, `/api/status`, and `/notices.txt` with the installed notices, and each service listener answers a path that no provider serves with the `501` `NotImplemented` error that the [provider guide](providers.md#matching-order) documents. Every listener is on `127.0.0.1` only, and the command exits with status 0 after SIGINT |
| `uninstall-refused` | `--uninstall` as `dev` without `sudo`, while the block is in place, exits with status 1, says that nothing was removed, names the command to run as root, and leaves the CLI, the block, and the permission |
| `uninstall-root` | As root, `--uninstall` takes away the permission, takes the block out, which leaves `/etc/hosts` byte for byte as the container started, and removes the installed files |
| `install-root-no-names` | While `dev` runs `azure-double start` with its default listeners, which name no host, and `/etc/hosts` has no block, the installer as root on a terminal doesn't ask: it prints the sentence from `hosts show` that says why nothing would change, then the command for later, and changes nothing else |
| `uninstall` | As `dev`, with no block, `--uninstall` removes the installed files without privilege, and a second run says there is nothing to remove |

The `start` check also prints `cold-start-ms <milliseconds>`: the time from launching `azure-double start` to its readiness line, which it prints once every listener accepts connections. The number is a measurement, and no check compares it with a limit.

The task records its containers in `target/hermetic/<run>/manifest.json` before creating each one, labels them `org.azure.double.run=<run>`, and removes exactly those containers when the checks end, whether they pass or fail. It never removes the image. `cargo xtask ci` doesn't run this task, since a CI step needs no container engine.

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

## cargo xtask ci
This task runs the standard CI suite, the checks listed in `STEPS` in [xtask/src/ci.rs](../xtask/src/ci.rs), in that order. The [CI workflow](../.github/workflows/ci.yml) runs the same task, so a local run checks what continuous integration checks. To add a check, add a step to `STEPS`. A CI step must run offline, need no container engine, and give the same result on each run.

Every step runs with `CARGO_BUILD_WARNINGS=deny`, so a compiler, Clippy, or rustdoc warning fails its step. The task runs every step even after one fails, so one run reports every failure. Before each step, it prints `==> <step>: <command>`. After the step's own output, it prints `ok <step>`, or `FAILED <step>: <exit status>`. To run one step alone, run the command it prints.

When every step passes, the last line is `all 8 steps passed` and the task exits with status 0. This run is shortened after the first step:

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
==> notices: cargo xtask notices --check
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask notices --check`
THIRD-PARTY-NOTICES.txt and portal/dist/notices.txt are current: 23 Rust crates listed.
ok notices
all 8 steps passed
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
==> notices: cargo xtask notices --check
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
     Running `target/debug/xtask notices --check`
THIRD-PARTY-NOTICES.txt and portal/dist/notices.txt are current: 23 Rust crates listed.
ok notices
1 of 8 steps failed: fmt
$ echo "exit $?"
exit 1
```

The suite doesn't run the real-engine lane, because the `hermetic_engine` test target needs Podman and the `engine` feature. The `clippy` step uses `--all-features`, so it still lints that target. The [hermetic runs page](hermetic-runs.md#check-cleanup-scope-with-podman) shows how to run the lane.
## cargo xtask deny

This task checks every crate in `Cargo.lock` against the [dependency policy](dependency-policy.md) in [deny.toml](../deny.toml). To check another manifest against the same policy, add `--manifest-path <path to Cargo.toml>` after `deny`. The policy page shows its output and the tests that cover it.

## cargo xtask guide-check

This task runs the commands in a guide the way a reader runs them, and fails when a command fails or prints other output than the guide shows, so the guide can't drift from the product. Without an argument, it checks the [getting-started guide](getting-started.md). To check another guide, give its path relative to the repository root. The task needs Podman, so `cargo xtask ci` doesn't run it.

The task reads each fenced block whose info string has the word `runnable` after the language. Each line that starts with `$ ` is a command, and a command line that ends with `\` continues on the next line. The lines up to the next command are the output that the guide shows. A `...` line stands for any number of lines, as in shortened output, and `[..]` within a line stands for any text, such as a time that differs on every run. Every other line and character must match exactly. A command must exit with status 0, unless the next command is `echo "exit $?"`, whose output shows the status. The task stops at the first command that fails, because later steps build on earlier ones.

One more word in the info string chooses where a block's commands run:

| Word | Where the commands run |
|---|---|
| None | On the *machine*: a container of the pinned Azure Linux 4 core image with no network. The commands run as a `dev` account, with the home directory a new account gets, in one Bash login shell, so variables and the working directory carry over from block to block, as in a terminal. |
| `build` | On this computer, in the repository root, in one Bash shell without `CARGO_TARGET_DIR`. With `copy=<directory>`, the task then copies each file in that directory into the machine's home directory. |
| `azure-cli` | In a container of the pinned Azure CLI image that shares the machine's network, so `127.0.0.1` reaches the same listeners. |
| `background` | On the machine, for one command that keeps running, such as `azure-double start`. The task waits about 30 seconds at most for the command to print the output that the guide shows, then runs the next blocks, as a reader does in a second terminal. Before the next `background` block, and after the last block, it sends SIGINT, as Ctrl+C does, and expects exit status 0. |

A block with `file=<name>` and no `runnable` in its info string, such as `json file=seed.json`, is written to that file in the machine's home directory. The task doesn't run a block with only a language. Every other word must be one this section names, and a block with words after its language must have `runnable` or `file=`. The task stops with an error otherwise, so a misspelled word, such as `console runable`, can't skip a check. GitHub reads only the first word of an info string, so the other words don't change how the page looks.

The containers belong to a [hermetic run](hermetic-runs.md), and the task removes them when it finishes, whether or not the guide passes. It prints the run ID first; if the task is interrupted, `cargo xtask run --runtime podman cleanup <ID>` removes them, as [Recover after interruption](hermetic-runs.md#recover-after-interruption) describes. The task pulls each image by digest only when Podman doesn't have it. [xtask/src/guide_check.rs](../xtask/src/guide_check.rs) holds both image digests.

The task prints `ok` with the guide line of each command it runs. When every command passes, it exits with status 0. This run is shortened after the install:

```console
$ cargo xtask guide-check
   Compiling xtask v0.1.0 (/work/xtask)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.77s
     Running `target/debug/xtask guide-check`
run 1f92008dc8753ba3-1c15800d66cb00bb
guide docs/getting-started.md
image mcr.microsoft.com/azurelinux/core:4-2026120601@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5
image mcr.microsoft.com/azure-cli:2.94.1@sha256:32a819682322c5479caff119b47bf5d74ee2c745f779220b719046560c37903a
ok docs/getting-started.md:20 $ cargo xtask package
ok copy target/package: SHA256SUMS azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh azure-double-0.1.0-x86_64-unknown-linux-gnu.tar.gz
ok docs/getting-started.md:27 $ sha256sum --check SHA256SUMS
ok docs/getting-started.md:30 $ sh azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh
ok docs/getting-started.md:32 $ azure-double --version
...
ok docs/getting-started.md:74 stopped with status 0
$ echo "exit $?"
exit 0
```

When a command fails, or prints other output than the guide shows, the task prints `FAILED`, the guide line, and the reason, removes the containers, and exits with status 1. In this run, the guide leaves out the `tenant import` step, so the next tenant gets the first version, `"1"`:

```console
$ cargo xtask guide-check
...
ok docs/getting-started.md:116 file seed.json
FAILED docs/getting-started.md:176 $ curl -sS -X POST http://127.0.0.1:7400/api/management/tenants \: the guide shows
    {"appRoleAssignments":0,"applications":0,"displayName":"Fabrikam","etag":"\"2\"","groups":0,"oauth2PermissionGrants":0,"servicePrincipals":0,"subscriptions":0,"tenant":"2b2134c0-3c61-489c-b772-e4b148903e1c","users":0}
but the command printed
    {"appRoleAssignments":0,"applications":0,"displayName":"Fabrikam","etag":"\"1\"","groups":0,"oauth2PermissionGrants":0,"servicePrincipals":0,"subscriptions":0,"tenant":"2b2134c0-3c61-489c-b772-e4b148903e1c","users":0}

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

## cargo xtask notices

This task writes [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt), which a release carries, and the same text to `portal/dist/notices.txt`, which the executable embeds. The text starts with the notices of the portal's web assets from [portal/THIRD-PARTY-NOTICES.txt](../portal/THIRD-PARTY-NOTICES.txt), then lists the license and notice texts of every Rust crate a release ships, read from the dependency graph. Run it after any change to `Cargo.lock` or to the portal's notices, and commit both files. With `--check`, the task changes nothing and fails when either file differs from what it would write, naming the file and each crate entry that was added, removed, or changed. `cargo xtask ci` runs the check. The [dependency policy](dependency-policy.md#release-notices) says which crates the file lists and what to do when a crate ships no license text. Add `--manifest-path <path to Cargo.toml>` to write or check the notices of another workspace.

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
