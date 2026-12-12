# Changelog

This file lists the notable changes in each Azure Double release, and the changes waiting for the next one. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Entries cover the changes that users and contributors notice. Each entry says what changed for them and ends with links to the pull request that made the change and to the contributor who opened it, in the form `([#42](https://github.com/Azure/double/pull/42) by [@contoso--dev](https://github.com/contoso--dev))`. Merge commits get no entry. Each release also names the contributors whose first pull request it contains.

## [Unreleased]

These changes are waiting for the next release.

### Added

- Design documents for the factory, the design principles and values, and the ambient conditions a test can control. ([#7](https://github.com/Azure/double/pull/7) by [@nihaue](https://github.com/nihaue))
- A design section on how the factory delivers services as a stack of small, dependent pull requests. ([#12](https://github.com/Azure/double/pull/12) by [@nihaue](https://github.com/nihaue))
- A contribution review agent for maintainers, with Rust review guidance. ([#13](https://github.com/Azure/double/pull/13) by [@nihaue](https://github.com/nihaue))
- The Rust workspace and the commands that build and check it. ([#14](https://github.com/Azure/double/pull/14) by [@nihaue](https://github.com/nihaue))
- `azure-double --help` shows usage, and the CLI rejects an invalid argument with an error that names it. ([#15](https://github.com/Azure/double/pull/15) by [@nihaue](https://github.com/nihaue))
- A local portal shell with shared navigation and the test-double notice on every page, checked in an offline browser. ([#16](https://github.com/Azure/double/pull/16) by [@nihaue](https://github.com/nihaue))
- `azure-double` and `azure-double --help` show a color banner above the help on an interactive terminal. ([#17](https://github.com/Azure/double/pull/17) by [@nihaue](https://github.com/nihaue))
- A changelog that credits each pull request and its contributor. ([#18](https://github.com/Azure/double/pull/18) by [@nihaue](https://github.com/nihaue))
- `cargo xtask deny` checks dependency licenses, duplicate versions, sources, and security advisories against `deny.toml`, and prints the commit of the advisory database it read. ([#19](https://github.com/Azure/double/pull/19) by [@nihaue](https://github.com/nihaue))
- An experiment that measures SQLite and in-memory state for the state store on five criteria. ([#31](https://github.com/Azure/double/pull/31) by [@nihaue](https://github.com/nihaue))
- An in-memory state engine with versioned conditional writes, and the decision to use it rather than SQLite. ([#20](https://github.com/Azure/double/pull/20) by [@nihaue](https://github.com/nihaue))
- A reference-model test that compares the state engine with a plain-Rust model over generated operation sequences. ([#32](https://github.com/Azure/double/pull/32) by [@nihaue](https://github.com/nihaue))
- A linearizability test that runs concurrent state engine writes through 12,000 `shuttle` schedules and checks every history against the reference model. ([#23](https://github.com/Azure/double/pull/23) by [@nihaue](https://github.com/nihaue))
- `cargo xtask run` gives each check its own run and records scratch directories before creating them, including directories created at the same time in one run. Cleanup removes only the directories the run created. ([#24](https://github.com/Azure/double/pull/24) by [@nihaue](https://github.com/nihaue))
- `cargo xtask run` records containers, networks, volumes, and images before creating them, and removes only the labeled resources it recorded. Its networks are internal, and it publishes a container port only on a loopback address. ([#25](https://github.com/Azure/double/pull/25) by [@nihaue](https://github.com/nihaue))
- CI runs `cargo xtask ci`, the standard CI suite, on every pull request and on pushes to `main`, in a Podman container with external networking disabled. The same command runs the suite locally and names each step that fails. The [real-engine lane](docs/hermetic-runs.md#check-cleanup-scope-with-podman) runs separately. ([#26](https://github.com/Azure/double/pull/26) by [@nihaue](https://github.com/nihaue))
- Dependabot checks weekly for new versions of the CI workflow's actions and of the crates the workspace depends on, and proposes a version update only after that version has been public for 7 days. ([#28](https://github.com/Azure/double/pull/28) by [@nihaue](https://github.com/nihaue))
- The `azure-double-ambient` crate supplies test-controlled sources for an environment's time, location, Azure region, and caller network address, and identifiers that a recorded seed reproduces. ([#27](https://github.com/Azure/double/pull/27) by [@nihaue](https://github.com/nihaue))
- `azure-double directory check <file>` checks a JSON directory configuration of tenants, users, groups, and applications. It reports the counts, or each field to fix, including fields it doesn't recognize, as JSON without echoing the file's values. ([#30](https://github.com/Azure/double/pull/30) by [@nihaue](https://github.com/nihaue))
- `azure-double portal start` serves the portal from the executable on `127.0.0.1` and reports live status at `/api/status`; Ctrl+C stops it on Windows and Unix. ([#35](https://github.com/Azure/double/pull/35) by [@nihaue](https://github.com/nihaue))
- The `azure-double-tls` crate creates a certificate authority for each installation that can certify only `localhost` and loopback addresses, issues the server certificate for `localhost`, and selects operator-supplied certificates for other host names. ([#36](https://github.com/Azure/double/pull/36) by [@nihaue](https://github.com/nihaue))
- `cargo xtask notices` writes the license texts of the third-party Rust crates in the release executable to `THIRD-PARTY-NOTICES.txt` and to the copy the portal serves, and `cargo xtask ci` fails when either is out of date. ([#42](https://github.com/Azure/double/pull/42) by [@nihaue](https://github.com/nihaue))
- `azure-double start` runs the portal and a listener for Resource Manager, the sign-in authority, Microsoft Graph, and Key Vault on `127.0.0.1`, serves every provider's routes, and prints the `az cloud register` command for those endpoints. ([#45](https://github.com/Azure/double/pull/45) by [@nihaue](https://github.com/nihaue))
- A management API on the portal listener reads and changes a running Azure Double. A provider declares each operation once, and the declaration is its HTTP route under `/api/management`, its `azure-double <noun> <verb>` command with text or `--output json` output, and its entry in the generated reference. The API accepts only loopback requests, refuses changes from other origins, and applies a change only at the version the caller read. ([#49](https://github.com/Azure/double/pull/49) by [@nihaue](https://github.com/nihaue))
- `azure-double tenant import` loads a Microsoft Entra tenant from Microsoft Graph resources with the IDs you choose, including users with passwords, guests, nested groups, applications with redirect URIs and certificates, service principals, app role assignments, and delegated permission grants. The tenants live in one store, `azure-double-directory`, that every provider can read. ([#49](https://github.com/Azure/double/pull/49) by [@nihaue](https://github.com/nihaue))
- `azure-double fault set` makes Microsoft Graph answer the next requests on a path with `429 Too Many Requests`, the `Retry-After` you choose, and Microsoft Graph's throttling error, for every caller or for one. ([#49](https://github.com/Azure/double/pull/49) by [@nihaue](https://github.com/nihaue))
- `azure-double certificate` prints settings that trust the installation root in one shell, exports it as PEM, and adds it to, removes it from, or replaces it in the Linux system trust store, saying what each change affects and how to undo it. ([#51](https://github.com/Azure/double/pull/51) by [@nihaue](https://github.com/nihaue))
- `azure-double start` serves HTTPS on each listener given an `https://` origin, with a certificate from the installation root for local names and the operator's certificate, chosen by server name, for any other host. HTTP stays the default. ([#51](https://github.com/Azure/double/pull/51) by [@nihaue](https://github.com/nihaue))
- `azure-double fault set` answers requests on any listener, over HTTP or HTTPS, with the status, JSON body, and headers you choose, such as a Resource Manager `503` with `x-ms-failurecause`. Without a body it answers only where Microsoft documents one, which today is Microsoft Graph's throttling error, and `--retry-after` is now optional. ([#<N>](https://github.com/Azure/double/pull/<N>) by [@nihaue](https://github.com/nihaue))

### Changed

- The README explains the project's purpose, scope, and tech stack. ([#9](https://github.com/Azure/double/pull/9) by [@nihaue](https://github.com/nihaue))
- Contributor instructions start in `AGENTS.md`, which links to the instructions for each task. ([#11](https://github.com/Azure/double/pull/11) by [@nihaue](https://github.com/nihaue))
- `cargo xtask deny` allows four exact older `rand`, `rand_core`, `getrandom`, and `windows-sys` versions, which the [dependency policy](docs/dependency-policy.md#allowed-duplicate-versions) explains, and still rejects any other duplicate version. ([#22](https://github.com/Azure/double/pull/22) by [@nihaue](https://github.com/nihaue))

[Unreleased]: https://github.com/Azure/double/commits/main
