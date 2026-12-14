# Contributing

Thank you for your interest in Azure Double. The [documentation overview](docs/overview.md) links to every page, and the [agent instructions](AGENTS.md) hold the rules for people and coding agents who change the repository.

## Before you start

Search [existing issues](https://github.com/Azure/double/issues) and [pull requests](https://github.com/Azure/double/pulls) before opening a new one. Use the issue templates for bug reports, feature requests, and documentation feedback. Discuss significant changes in an issue before starting work.

Do not post credentials, private customer data, or security vulnerabilities in issues or pull requests. Follow [SECURITY.md](SECURITY.md) for private vulnerability reporting.

## Build and check the Rust workspace

Run `cargo xtask ci` from the repository root using the toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml). It runs the standard CI suite, the same checks that the [CI workflow](.github/workflows/ci.yml) runs. The [cargo xtask ci](docs/xtask.md#cargo-xtask-ci) section lists where the checks are defined, shows the task's output, and explains how to add a check.

The version test starts the built executable and checks its output against the package version. The `lint-fixtures` task runs Clippy on deliberately incorrect examples outside the workspace. It checks which warnings each example produces, so a missing warning is a failure even if another example produces the same warning.

The `deny` task runs `cargo deny check licenses bans sources advisories` against the [dependency policy](docs/dependency-policy.md) in [deny.toml](deny.toml) and prints the commit of the advisory database the check read. If a fetch changes the database during the check, the task runs the check again. The task and its tests need [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) and Git.

The task never downloads anything, so prepare the workspace before the first run:

1. Run `cargo install cargo-deny --version 0.22.3 --locked`. Afterwards, `cargo deny --version` prints `cargo-deny 0.22.3`. Use the version pinned in [.github/workflows/ci.yml](.github/workflows/ci.yml), and change both together.
2. Run `cargo deny fetch db` to download the [RustSec advisory database](https://github.com/rustsec/advisory-db). The command exits with status 0.
3. Run `cargo fetch --locked` to download every crate in `Cargo.lock`, including crates built only for other platforms. The command exits with status 0.

Run step 2 again when the task reports the database as stale or missing.

The `xtask` alias in [.cargo/config.toml](.cargo/config.toml) runs `cargo run --package xtask`, and that Cargo builds the task before the task can pass `--offline` to cargo-deny. To keep the build offline as well, run the task in a prepared workspace through Cargo's offline flags:

```shell
cargo run --offline --locked --package xtask -- deny
```

Add `--manifest-path <path to Cargo.toml>` after `deny` to check another manifest's dependency graph against the same policy. The task runs cargo-deny in that manifest's directory, so the Cargo configuration beside the manifest applies. The tests use this option to run the task on fixtures in `tests/deny-fixtures` that break the policy.

The `notices` task writes [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) and its copy `portal/dist/notices.txt` from the portal's notices in `portal/THIRD-PARTY-NOTICES.txt` and the dependency graph, with the license and notice texts of every Rust crate a release ships. After a change to `Cargo.lock` or to the portal's notices, run `cargo xtask notices` and commit both files in the same pull request. `cargo xtask ci` runs `cargo xtask notices --check`, which fails when either file is stale or a shipped crate has no license text. The [dependency policy](docs/dependency-policy.md#release-notices) explains each failure.

Each test run gets its own Cargo home with a small advisory database built by the test, so no test reads the advisory database on your machine. The workspace test copies every crate in `Cargo.lock` into its Cargo home with `cargo vendor`, so it needs the crates that `cargo fetch --locked` downloads. To check the workspace against the current advisory database, run the `deny` task.

Submit a change to `deny.toml` in its own pull request. The exception is a newly allowed license: add it in the pull request that adds the dependency needing it, with a comment beside it naming that dependency.

On Linux, the [CLI tests](crates/azure-double/tests/cli.rs) whose names start with `terminal::` run the executable on a pseudo-terminal to check the help banner. They create the pseudo-terminal with the `script` command from util-linux. Before you run them, check that `script --version` prints a line that starts with `script from util-linux`. To run only these tests, run `cargo test --locked -p azure-double --test cli terminal::`.

If `script` isn't on the `PATH`, each of these tests fails with a panic message that starts with `script from util-linux starts:` and names the error. The `cargo test` command then exits with status 101. On other operating systems, Cargo doesn't compile these tests, so `cargo test` neither runs nor lists them. To check the banner from another operating system, run them on Linux, such as in a Linux container.

The [OpenSSL certificate tests](crates/azure-double-tls/tests/name_constraint_openssl.rs) check the installation root with the `openssl` command. They build only with the `engine` feature of `azure-double-tls`. `cargo xtask ci` compiles them for Clippy but doesn't run them. When `openssl` isn't on the `PATH`, each test fails with a panic message that starts with `could not start openssl`. To run them, run this command from the repository root:

```shell
cargo test --locked -p azure-double-tls --features engine --test name_constraint_openssl
```

With OpenSSL 3.0, the target reports `test result: ok. 5 passed`. The [certificates design](docs/design/certificates.md#tests) explains what the tests check.

The tests in the following table check the [certificate commands](docs/cli.md#manage-the-installation-root) with programs outside the Rust toolchain, so each one builds only with a feature of `azure-double`. `cargo xtask ci` compiles them for Clippy but doesn't run them. A test fails, rather than being skipped, when a program it needs is missing.

| Test target | Feature | Needs | What it shows |
|---|---|---|---|
| [`certificate_env_curl`](crates/azure-double/tests/certificate_env_curl.rs) | `engine` | `sh` and `curl` | curl connects with certificate checks on, using the `env` settings or the `export` file, and no trust store changes. |
| [`certificate_env_dotnet`](crates/azure-double/tests/certificate_env_dotnet.rs) | `engine` | `sh` and the .NET 10 SDK | A .NET `HttpClient` connects with the `env` settings, still trusts the system's roots, and no trust store changes. It restores no packages, so it runs without a network. |
| [`trust_store`](crates/azure-double/tests/trust_store.rs) | `trust-store` | A Debian, Ubuntu, Fedora, or Azure Linux container, run as root | `trust`, `untrust`, and `rotate` change the system trust store only as they say, `untrust` restores it, and `rotate` leaves one root. |

Run the first two from the repository root:

```shell
cargo test --locked -p azure-double --features engine --test certificate_env_curl --test certificate_env_dotnet
```

The `trust_store` tests change the trust store of the system they run on, so run them only inside a disposable container, never on your own machine. They refuse to run outside a container or as a user other than root, and they must run one at a time:

```shell
cargo test --locked -p azure-double --features trust-store --test trust_store -- --test-threads=1
```

Each target reports how many tests passed: 2 for `certificate_env_curl`, 1 for `certificate_env_dotnet`, and 4 for `trust_store`.

The [`hosts_file`](crates/azure-double-provider-example/tests/hosts_file.rs) test checks the [one-time setup for public host names](docs/cli.md#reach-azure-double-at-public-host-names) on Linux. It builds only with the `hosts-file` feature of `azure-double-provider-example`. As root, it runs `azure-double hosts apply` and `remove`, and as an account with no privileges, it starts Azure Double on port 443 and runs a plain `curl` against `login.microsoftonline.com`, `graph.microsoft.com`, and a vault's name. It shows that the setup lets that account listen on port 443, that each name reaches its listener only while the block is in place, that a new vault's name follows a second `apply`, that after an upgrade replaces the program `show` plans the permission again, an `apply` by that account on a hosts file it owns writes the entries and names the command that gives the permission, and `apply` as root gives it while Azure Double runs, and that `remove` restores `/etc/hosts` byte for byte and takes the permission away. It changes `/etc/hosts`, the system trust store, and a program file's capabilities, so it refuses to run outside a container or as a user other than root. It needs `curl`, `getcap` and `setcap`, and `update-ca-certificates` or `update-ca-trust`. Run it in a container with the network off and with ports below 1024 kept for privileged programs, the Linux default that some container engines change:

```shell
podman run --network none --sysctl net.ipv4.ip_unprivileged_port_start=1024 ...
cargo test --locked -p azure-double-provider-example --features hosts-file --test hosts_file -- --test-threads=1
```

The target reports `test result: ok. 1 passed`.

See the [local portal guide](portal/README.md) to build the static assets, check them in a browser, and [check accessibility with AI-Scan](portal/README.md#check-accessibility-with-ai-scan).

The [management reference](docs/management-reference.md) and the example provider's [management reference](crates/azure-double-provider-example/management-reference.md) are generated from the management declarations, and the `reference_page` tests fail when either is stale. After you add or change a management operation, regenerate them from the repository root and commit them with the change:

```shell
UPDATE_REFERENCE=1 cargo test --locked -p azure-double --test management reference_page
UPDATE_REFERENCE=1 cargo test --locked -p azure-double-provider-example --test management reference_page
```

[Manage Azure Double](docs/management.md#declare-management-operations-in-a-provider) describes how a provider declares its operations.

`cargo xtask package` builds the Linux release of `azure-double`: an installer, a `tar.gz` archive, and `SHA256SUMS`, in `target/package`. `cargo xtask artifact-check` then installs that release in a clean Azure Linux 4 container, with no network, source tree, or compiler, and checks the installed CLI and every listener of `azure-double start`. The check needs Podman on the `PATH`, so `cargo xtask ci` doesn't run it. Run both after a change to the release, the installer, or what the CLI prints or serves:

```shell
cargo xtask package
cargo xtask artifact-check
```

The check prints `ok` for each of its 12 checks and exits with status 0. [Development tasks](docs/xtask.md#cargo-xtask-artifact-check) lists the checks and shows the output, and the [CLI guide](docs/cli.md#install-the-cli) describes the release files and how users install them. The [artifact tests](xtask/tests/artifact.rs) build only with the `engine` feature of `xtask`. They run the check with Podman, and fail when Podman isn't on the `PATH`:

```shell
cargo test --locked -p xtask --features engine --test artifact
```

The [`container_image`](xtask/tests/container_image.rs) test checks the [container image](docs/container-image.md) that [`container/Containerfile`](container/Containerfile) builds. It builds only with the `engine` feature of `xtask`, so `cargo xtask ci` doesn't run it. It builds the image with Podman from the Linux x86-64 executable that `AZURE_DOUBLE_LINUX_BINARY` names, runs it with `--network none` and a read-only root file system, waits for the portal's readiness answer, runs a management operation, and checks that the container runs as user `65532` and writes the installation root under `XDG_STATE_HOME`. It fails, rather than skips, when Podman or the executable is missing. Run it after a change to the recipe or to where Azure Double keeps its state:

```shell
cargo build --release --locked --package azure-double
AZURE_DOUBLE_LINUX_BINARY=target/release/azure-double cargo test --locked -p xtask --features engine --test container_image
```

The target reports `test result: ok. 1 passed`.

After a change to the [getting-started guide](docs/getting-started.md), the release, or what a command in the guide prints, run [cargo xtask guide-check](docs/xtask.md#cargo-xtask-guide-check), which runs each command in the guide and checks that it prints what the guide shows.

## Continuous integration

The CI workflow runs on every pull request, whatever its base branch, and on every push to `main`. Its job checks out the commit under test on an Ubuntu runner and uses Podman to run an [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/) 4 container image pinned by digest, in two stages.

First, a networked container prepares everything the suite needs. As root, it installs the C compiler and linker, Git, `script`, and the `dev` account, and receives a copy of the checkout. As `dev`, it verifies the SHA-256 checksum of `rustup-init`, installs the toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml) and cargo-deny, and downloads the advisory database and every crate in `Cargo.lock`. Cargo downloads crates from crates.io. The job saves the container as a local image and removes it. The workflow caches nothing between runs.

Then a new container from that image runs with `--network none`, so its only network interface is loopback. An isolation check opens a TCP connection to `192.0.2.1`, an address reserved for documentation. It passes only when the connection fails with `Network is unreachable`, and it prints that error. The container then runs `cargo xtask ci` as `dev` with `CARGO_NET_OFFLINE=true`. The job fails when the isolation check or any step of `cargo xtask ci` fails, and its log shows both results.

The workflow can only read the repository contents. Each action it uses is pinned to a full commit SHA, with its version tag in a comment. Adding a check changes only `xtask`.

[Dependabot](https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference) checks weekly for new versions of the workflow's actions and of the crates the workspace depends on, as set in [.github/dependabot.yml](.github/dependabot.yml). It proposes a version update only after that version has been public for 7 days, which gives others time to find and report a compromised release. Security updates don't wait. Action updates arrive together in one pull request, and each crate update arrives in its own. Action updates keep each action pinned to a full commit SHA with the version tag in a comment, as GitHub's [supported ecosystems page](https://docs.github.com/en/code-security/reference/supply-chain-security/supported-ecosystems-and-repositories#github-actions) describes.

## Submitting a pull request

1. Fork the repository and create a branch for your change.
2. Keep the change focused and update related documentation.
3. Check spelling, Markdown rendering, and any links you add or change. Preview issue forms on GitHub when changing them.
4. Open an independent pull request against `Azure/double`'s `main` branch. In a [factory stack](docs/design/factory.md#delivering-services-in-a-pull-request-stack), target the preceding branch so reviewers see only your change. If you work from a fork, target `main`; maintainers retarget stacked pull requests. When the pull request below yours merges, retarget yours to `main` and rebase. Describe the motivation, summarize the changes, link related issues, and explain how you validated the change.
5. Add an entry for your change under `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md), in the format its introduction describes. The [contribution review](.github/skills/contribution-review/SKILL.md#review-the-contribution) describes how reviewers check it. You know the pull request number only after you open the pull request, so add the changelog entry in a second push.

No dependencies need to be installed for documentation-only contributions. Follow the repository's `.editorconfig` settings and keep Markdown prose paragraphs on one line.

## Review your change with the contribution review agent

The `contribution-review` custom agent reviews a pull request, a local change, a feature request, or selected Rust files against the repository's rules. It returns a report to you and doesn't post comments or change files. The [contribution review skill](.github/skills/contribution-review/SKILL.md) lists what it checks and the report format.

To review a local change with [GitHub Copilot CLI](https://docs.github.com/en/copilot/concepts/copilot-surfaces/copilot-cli):

1. In your worktree, run `copilot --agent contribution-review`. In a session that's already running, enter `/agent contribution-review` instead. Copilot CLI starts with the contribution review agent selected.
2. Ask for the review and name the base, for example "Review my local change against main." For a stacked branch, name the preceding branch. The agent replies with a report headed `Contribution review: <result>`, where the result is `changes needed`, `ready for maintainer review`, or `no problems found`.
3. Fix each row under **What to fix**, then ask for the review again. The report says `no problems found`, or `ready for maintainer review` when a maintainer still needs to look at the change.

## Contributor License Agreement

All contributions must be made subject to Microsoft's [Contributor License Agreement (CLA)](https://cla.opensource.microsoft.com/), declaring that you have the right to, and actually do, grant us the rights to use your contribution.

When you submit a pull request, the CLA bot determines whether you need to sign the CLA and decorates the pull request appropriately. Follow any instructions provided by the bot before your contribution can be accepted. You generally only need to sign once across repositories using Microsoft's CLA.

## Code of conduct

This project has adopted the [Microsoft Open Source Code of Conduct](CODE_OF_CONDUCT.md). For more information, see the [Code of Conduct FAQ](https://opensource.microsoft.com/codeofconduct/faq/) or contact [opencode@microsoft.com](mailto:opencode@microsoft.com) with questions or comments.
