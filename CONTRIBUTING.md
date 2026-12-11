# Contributing

Thank you for your interest in Azure Double.

## Before you start

Search [existing issues](https://github.com/Azure/double/issues) and [pull requests](https://github.com/Azure/double/pulls) before opening a new one. Use the issue templates for bug reports, feature requests, and documentation feedback. Discuss significant changes in an issue before starting work.

Do not post credentials, private customer data, or security vulnerabilities in issues or pull requests. Follow [SECURITY.md](SECURITY.md) for private vulnerability reporting.

## Build and check the Rust workspace

Run these commands from the repository root using the toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml):

```shell
cargo build --workspace --locked
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo xtask lint-fixtures
```

The version test starts the built executable and checks its output against the package version. The last command runs Clippy on deliberately incorrect examples outside the workspace. It checks which warnings each example produces, so a missing warning is a failure even if another example produces the same warning.

See the [local portal guide](portal/README.md) to build the static assets and check them in a browser.

## Submitting a pull request

1. Fork the repository and create a branch for your change.
2. Keep the change focused and update related documentation.
3. Check spelling, Markdown rendering, and any links you add or change. Preview issue forms on GitHub when changing them.
4. Open an independent pull request against `Azure/double`'s `main` branch. In a [factory stack](docs/design/factory.md#delivering-services-in-a-pull-request-stack), target the preceding branch so reviewers see only your change. Describe the motivation, summarize the changes, link related issues, and explain how you validated the change.

For factory service changes, follow [Deliver a service change](factory/runner/README.md) to create isolated worktrees, reconcile review feedback, and check a dependent pull request. No dependencies need to be installed for documentation-only contributions. Follow the repository's `.editorconfig` settings and keep Markdown prose paragraphs on one line.

## Contributor License Agreement

Most contributions require you to agree to a [Contributor License Agreement (CLA)](https://cla.opensource.microsoft.com/) declaring that you have the right to, and actually do, grant us the rights to use your contribution.

When you submit a pull request, a CLA bot may determine whether you need to provide a CLA and decorate the pull request appropriately. Follow any instructions provided by the bot. You generally only need to do this once across repositories using Microsoft's CLA.

## Code of conduct

This project has adopted the [Microsoft Open Source Code of Conduct](CODE_OF_CONDUCT.md). For more information, see the [Code of Conduct FAQ](https://opensource.microsoft.com/codeofconduct/faq/) or contact [opencode@microsoft.com](mailto:opencode@microsoft.com) with questions or comments.
