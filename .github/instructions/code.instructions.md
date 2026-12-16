---
description: Rules for writing or changing code in Azure Double, including Rust.
applyTo: "**/*.rs,**/Cargo.toml,**/Cargo.lock,**/clippy.toml,**/rustfmt.toml,**/rust-toolchain.toml,**/deny.toml"
---

# Code instructions

Follow the [evidence and testing instructions](evidence.md) for every code change.

- Before writing code, ask the test questions in [Stay on the machine](../../docs/design/principles.md#p1-stay-on-the-machine), [No telemetry leaves the machine](../../docs/design/principles.md#p2-no-telemetry-leaves-the-machine), [Support only proven behavior](../../docs/design/principles.md#p3-support-only-proven-behavior), [Work with the clients customers ship](../../docs/design/principles.md#p4-work-with-the-clients-customers-ship), [Tests control every input](../../docs/design/principles.md#p7-tests-control-every-input), and [No locks](../../docs/design/principles.md#p9-no-locks).
- Follow [Maintainable code](../../docs/design/principles.md#p11-maintainable-code) and verify behavior with automated tests ([Evidence decides](../../docs/design/principles.md#p13-evidence-decides)). Keep each unit short and simple, with few parameters. Give each module one concern and keep dependencies between components small. Keep top-level components similar in size. Follow the SOLID principles. Write code for scenarios that exist and extract shared code when a second real use needs it ([Don't repeat yourself (DRY)](../../docs/design/principles.md#p14-dont-repeat-yourself-dry)).
- Time and the caller's location come from test-controlled sources ([Tests control every input](../../docs/design/principles.md#p7-tests-control-every-input)).
- Guard against invalid states the code can reach. Don't add checks for states the code rules out.
- A change SHOULD NOT add a dependency. Write a small utility rather than taking a package for a few lines of code. Take a dependency when writing it yourself means thousands of lines of high-risk code. Explain a new direct dependency's purpose and why writing the code costs more in the pull request.
- Format Rust with `rustfmt`. Follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/) and the [Pragmatic Rust Guidelines](https://microsoft.github.io/rust-guidelines/). Before committing Rust changes, run `cargo xtask ci` ([development tasks](../../docs/xtask.md#cargo-xtask-ci)) and fix findings on the changed lines.
- When a change touches startup (`azure-double start` or the server in `crates/azure-double/src/server`), the request path of a provider, or the state store in `crates/azure-double-state`, measure it with [cargo xtask bench](../../docs/xtask.md#cargo-xtask-bench) ([Fast](../../docs/design/principles.md#p10-fast)).
  - Measure the base commit and the change one after the other in the same idle Azure Linux 4 environment, with the pinned toolchain and matching workloads and options. Run the task in a checkout of each revision, because `--exe` changes only the startup and request rows.
  - Compare a row only when both revisions measure the same workload for it. Each checkout defines its own workloads, so the same command and row name can measure different work, such as when the change edits a benchmark's fixture or requests. Mark such a row as not comparable, say what differs, and don't flag a slowdown for it.
  - Put both tables in the pull request with both commit SHAs and the commands that produced them. When no row exercises the changed path, say so.
  - For each comparable row, flag a slowdown relative to the base: a median slower than the base by more than the spread between the base row's minimum and its 90th percentile.
  - Separately from that flag, check each measured time against its approved budget and link the budget. A row can stay within that spread and miss its budget, or exceed the spread and meet it. When no approved budget exists for a row, mark its budget as unverified. Don't derive one from the base or from another row.
  - Fix a flagged slowdown and a time over its budget. The only exception is the one Fast gives: fidelity that [Support only proven behavior](../../docs/design/principles.md#p3-support-only-proven-behavior) or [Work with the clients customers ship](../../docs/design/principles.md#p4-work-with-the-clients-customers-ship) requires may cost time, with the measurement and the reason stated in the change. Another explanation doesn't meet it.
  - Don't add the task to continuous integration, because shared runners vary too much for their timings to compare.
