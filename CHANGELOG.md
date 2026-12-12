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
- `cargo xtask ci --runtime podman` runs the standard CI suite on the committed `HEAD` in a pinned Azure Linux container with no network and no host mounts. A CI job checks that two of these runs from separate worktrees can overlap without sharing container names, ports, or run records. ([#37](https://github.com/Azure/double/pull/37) by [@nihaue](https://github.com/nihaue))
- An opt-in pre-commit hook runs rustfmt and Clippy on the staged files before each commit. `cargo xtask lint-map`, a new step in the standard CI suite, checks that the review guide's map from guidelines to lints lists exactly the lints the workspace configures. ([#38](https://github.com/Azure/double/pull/38) by [@nihaue](https://github.com/nihaue))
- A dev container on Azure Linux 4, pinned by digest and run as the `dev` account, builds the workspace and runs `cargo xtask ci` with the network off. The contribution guide shows how to build it with Podman. ([#39](https://github.com/Azure/double/pull/39) by [@nihaue](https://github.com/nihaue))
- A Copilot CLI plugin for contributors, `azure-double` in `factory/`, and a marketplace catalog that installs it from a checkout. Installation tests check the plugin manifest against the pinned Agent Plugins 1.0.0 schema and install the plugin in an offline container with a fresh Copilot profile. ([#40](https://github.com/Azure/double/pull/40) by [@nihaue](https://github.com/nihaue))
- Ten factory agents in the contributor plugin, each a part-time expert consultant with an explicit tool grant, and session-start hooks that give a new Copilot CLI session the table of agents and their roles. A check compares the agents with the table and runs both hooks. ([#44](https://github.com/Azure/double/pull/44) by [@nihaue](https://github.com/nihaue))
- `factory-schemas` checks a specification pack, the record of what each emulator scenario tests and the source that supports its expected result, and writes the coverage matrix as JSON or a Markdown table. Each scenario must cite a source with its license and either a version or a retrieval date and the retained text. An expected result that the sources don't settle is marked undetermined or disputed and can't carry run evidence. Each matrix cell shows the highest evidence level the cited run outputs support: inventoried, implemented, reference-compared, or released-client passed. The dependency policy allows the Unicode-3.0 license, which `unicode-ident` requires for its Unicode data tables. ([#46](https://github.com/Azure/double/pull/46) by [@nihaue](https://github.com/nihaue))
- `runner validate --workflow <file>` checks a factory workflow definition before any of its steps run. It reads the file as strict YAML, checks each step's inputs, output schema, validation command, transitions, and attempt, time, and spending limits, and rejects a definition with a path to `complete` that skips a required check. A JSON Schema describes the format, and the tests keep the schema and the validator in step. The dependency policy allows the Zlib license, which `foldhash` uses. ([#47](https://github.com/Azure/double/pull/47) by [@nihaue](https://github.com/nihaue))

### Changed

- The README explains the project's purpose, scope, and tech stack. ([#9](https://github.com/Azure/double/pull/9) by [@nihaue](https://github.com/nihaue))
- Contributor instructions start in `AGENTS.md`, which links to the instructions for each task. ([#11](https://github.com/Azure/double/pull/11) by [@nihaue](https://github.com/nihaue))
- `cargo xtask deny` allows four exact older `rand`, `rand_core`, `getrandom`, and `windows-sys` versions, which the [dependency policy](docs/dependency-policy.md#allowed-duplicate-versions) explains, and still rejects any other duplicate version. ([#22](https://github.com/Azure/double/pull/22) by [@nihaue](https://github.com/nihaue))

[Unreleased]: https://github.com/Azure/double/commits/main
