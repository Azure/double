# Emulator architecture

This page describes the code of the Azure Double emulators as it exists in the repository: the Rust workspace, its crates, and how they relate. The [factory design](design/factory.md) describes the factory that builds the emulators. The [documentation overview](overview.md) links to every other page.

## Workspace

Azure Double is one Cargo workspace, defined in the root [Cargo.toml](../Cargo.toml). The workspace members are every crate under [crates](../crates) plus [xtask](../xtask). The [lint fixtures](../tests/lint-fixtures) crate sits outside the workspace, so its deliberate lint violations never fail a workspace build.

The graph shows the workspace members, the code outside the workspace, and how they relate:

```mermaid
graph LR
    subgraph workspace["Cargo workspace"]
        cli["azure-double<br/>command-line program"]
        xtask["xtask<br/>development tasks"]
    end
    fixtures["tests/lint-fixtures<br/>excluded from the workspace"]
    portal["portal<br/>static pages, built with Node.js"]
    policy["Cargo.toml and clippy.toml<br/>lint policy"]
    xtask -- "runs Clippy on" --> fixtures
    xtask -- "builds" --> portal
    xtask -- "reads workspace lints from" --> policy
    policy -- "applies to" --> cli
    policy -- "applies to" --> xtask
```

| Crate | Path | Role |
|---|---|---|
| `azure-double` | [crates/azure-double](../crates/azure-double) | The command-line program. [src/cli.rs](../crates/azure-double/src/cli.rs) parses the arguments and writes help, the version, or a usage error. [src/banner.rs](../crates/azure-double/src/banner.rs) draws the banner above the help on an interactive terminal. The [CLI guide](cli.md) shows its output. |
| `xtask` | [xtask](../xtask) | Development tasks, run as `cargo xtask <task>`. The [xtask page](xtask.md) describes each task. |
| `lint-fixtures` | [tests/lint-fixtures](../tests/lint-fixtures) | Deliberately incorrect code that proves each lint in the policy fires. |

The [portal](../portal) folder sits outside the Cargo workspace. Its `build.mjs` renders static pages that identify the local test environment and bundles the [Fluent UI](https://github.com/microsoft/fluentui) link component into one local script. The [portal page](portal.md) shows the pages, and the [portal README](../portal/README.md) describes building and checking them.

The workspace pins its toolchain in [rust-toolchain.toml](../rust-toolchain.toml) and its formatting in [rustfmt.toml](../rustfmt.toml).

## Lint policy

The `[workspace.lints]` table in [Cargo.toml](../Cargo.toml) applies to every member. It forbids unsafe code, warns on missing documentation, and turns on the Clippy `pedantic` and `cargo` groups plus selected restriction lints. The continuous integration build treats every warning as an error.

[clippy.toml](../clippy.toml) bans types and methods that break a design principle:

- **[No locks](design/principles.md#p9-no-locks).** `Mutex`, `RwLock`, `Condvar`, `OnceLock`, and `LazyLock` are disallowed types. Shared state uses ownership, a channel, or an atomic version check.
- **[Tests control every input](design/principles.md#p7-tests-control-every-input).** `SystemTime::now`, `Instant::now`, and their `elapsed` methods are disallowed. Code reads time from an injected clock.

The [dependency policy](dependency-policy.md) in [deny.toml](../deny.toml) covers the crates the workspace depends on: their licenses, versions, sources, and security advisories. The [design principles](design/principles.md) define both principles. The `cargo xtask lint-fixtures` task proves that each lint in the policy still fires; the [xtask page](xtask.md#cargo-xtask-lint-fixtures) shows its output.
