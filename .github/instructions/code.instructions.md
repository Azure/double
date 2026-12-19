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
- When a change touches startup (`azure-double start` or the server in `crates/azure-double/src/server`), the request path of a provider, or the state store in `crates/azure-double-state`, compare the base commit and the change with [cargo xtask bench](../../docs/xtask.md#cargo-xtask-bench) as [Compare two revisions](../../docs/xtask.md#compare-two-revisions) describes, and put its report in the pull request ([Fast](../../docs/design/principles.md#p10-fast)).
  - Fix a slowdown that this comparison flags, unless the change meets the exception that [Fast](../../docs/design/principles.md#p10-fast) gives. Another explanation doesn't meet it. Only the comparison's repeated, alternating runs flag a slowdown. A single run of each revision doesn't.
  - Separately from that comparison, check each of the change's medians against its row's approved budget, and link the budget. A row can show no slowdown and miss its budget, or show a slowdown and meet it. When no approved budget exists for a row, mark its budget as unverified. Don't derive one from the base or from another row.
  - Fix a time over its budget, unless the change meets the exception that [Fast](../../docs/design/principles.md#p10-fast) gives. Another explanation doesn't meet it.
  - Don't add the task to continuous integration.
