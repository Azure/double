# Container Images and Tool Pins

Update the container images and the pinned tools: `xtask/ci/azure-linux-image`, `xtask/ci/distribution-images`, the base images of the product and tool `Containerfile`s that don't read theirs from `xtask/ci/azure-linux-image`, the pins in `xtask/ci/prepare.sh` and their copies, and `rust-toolchain.toml`. The client images under `tests/`, such as the Azure CLI, .NET SDK, and Java images, are clients under test, which [clients.md](clients.md) covers.

- Pin each image by digest, as the pinned version rule of [cargo xtask lint-content](../../../../docs/xtask.md#cargo-xtask-lint-content) requires. Take a newer digest of the same tag, or a newer tag of the same release line, past the cooldown. A dated tag such as Azure Linux's `4-<yyyymmddNN>` carries its build date; otherwise use the image's `created` time from `podman image inspect` or the registry, or the tool's release date.
- Change a tool's version and checksum together, and change each pin and its copies in one commit, as the change table in [CONTRIBUTING](../../../../CONTRIBUTING.md#build-and-check-the-rust-workspace) says.
- Checks: [cargo xtask dev-container-pins](../../../../docs/xtask.md#cargo-xtask-dev-container-pins), `cargo xtask lint-content`, the local checks that the change table names for the image, and `cargo xtask ci` on the branch.
- A major upgrade moves an image to a new release line, or changes `rust-toolchain.toml`.
