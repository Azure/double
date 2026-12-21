# Use the dev container

The [dev container](https://containers.dev/) in [.devcontainer](../.devcontainer/devcontainer.json) is the supported development environment, and [Podman](https://podman.io/) is the container runtime. Its [Containerfile](../.devcontainer/Containerfile) starts from an [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/) 4 base image pinned by digest. It installs Git, `script`, and the C compiler and linker from the Azure Linux package repositories, then the Rust toolchain pinned in [rust-toolchain.toml](../rust-toolchain.toml) with Clippy and rustfmt, and cargo-deny. The container runs as the `dev` account. To open the repository in it from Visual Studio Code, set the Dev Containers extension's `dev.containers.dockerPath` setting to `podman`; the extension then builds the image and runs `cargo fetch --locked` and `cargo deny fetch db` once after it creates the container.

Provisioning and checking are separate. Building the image downloads the system packages, the toolchain, and cargo-deny. Fetching the locked crates and the advisory database into Cargo's home is the only other step that uses the network. [xtask/ci/prepare.sh](../xtask/ci/prepare.sh) retries the rustup and cargo-deny downloads and the advisory database fetch when the network fails. `cargo xtask ci` then runs with the network off. The Containerfile takes its base image and Rust toolchain as the `AZURE_LINUX_IMAGE` and `RUST_TOOLCHAIN` build arguments, with no default. [xtask/ci/build-args.sh](../xtask/ci/build-args.sh) prints both as `NAME=value` lines, read from [xtask/ci/azure-linux-image](../xtask/ci/azure-linux-image) and the channel in `rust-toolchain.toml`, for `podman build --build-arg-file`. The dev container's `initializeCommand` runs the script through Git, which brings its own `sh` on Windows, and writes `.devcontainer/build-args`, which the build reads. The Contoso Expenses sample's dev container does the same from the sample folder. The [`dev_container_cli`](../xtask/tests/dev_container_cli.rs) test opens both dev containers with the [Dev Containers CLI](https://github.com/devcontainers/cli), as an editor does, in a scratch checkout with test pins. A stand-in for Podman records the build, and the test checks that the build reads the file that `initializeCommand` wrote, with the test pins, and builds the dev container's Containerfile from its context. It builds only with the `engine` feature of `xtask`, and fails when `DOUBLE_TEST_DEVCONTAINER_CLI` doesn't name the CLI. CI runs it in its `runtime (dev container CLI)` job. Run it with Node.js and npm:

```bash
npm ci --prefix xtask/tests/dev-container-cli
DOUBLE_TEST_DEVCONTAINER_CLI="$PWD/xtask/tests/dev-container-cli/node_modules/.bin/devcontainer" cargo test --locked -p xtask --features engine --test dev_container_cli
```

A build without the arguments fails at once. The Containerfile repeats the rustup and cargo-deny pins in [xtask/ci/prepare.sh](../xtask/ci/prepare.sh), the script that prepares the CI and release containers. The [Contoso Expenses sample's Containerfile](../samples/contoso-dotnet/.devcontainer/Containerfile) repeats the same pins except cargo-deny's. `cargo xtask dev-container-pins` fails, naming the pin, when a copy differs from its source. The workspace tests run it, so `cargo xtask ci` fails too. Change a pin and its copies in the same commit. `INSTALL_CARGO_DENY=false` builds the image without cargo-deny, as the CI portal check does, and `cargo deny` then isn't in the image. To download crates through a mirror of crates.io, set `CARGO_REGISTRY_MIRROR` to the mirror's sparse index URL, such as `sparse+https://example.com/index/`, before opening the container, or pass it with `--build-arg` as below.

To build the image and run the checks from a terminal, run these commands from the repository root in Bash. The workspace runs from a volume that holds a clone of the repository, so build output stays out of your working tree.

```bash
podman build --tag azure-double-dev --build-arg-file <(sh xtask/ci/build-args.sh) --build-arg "CARGO_REGISTRY_MIRROR=${CARGO_REGISTRY_MIRROR:-}" --file .devcontainer/Containerfile .devcontainer
podman run --rm --network none azure-double-dev sh -c 'grep -E "^(ID|VERSION_ID)=" /etc/os-release && id -un'
podman volume create azure-double-workspace
podman volume create azure-double-registry
podman volume create azure-double-advisory-dbs
podman run --rm --volume "$PWD:/source:ro" --volume azure-double-workspace:/workspaces/double azure-double-dev git -c safe.directory='*' clone --quiet /source /workspaces/double
set -- --volume azure-double-workspace:/workspaces/double --volume azure-double-registry:/home/dev/.cargo/registry --volume azure-double-advisory-dbs:/home/dev/.cargo/advisory-dbs --workdir /workspaces/double
podman run --rm "$@" azure-double-dev sh -c 'cargo fetch --locked && cargo deny fetch db'
podman run --rm --network none --env CARGO_NET_OFFLINE=true "$@" azure-double-dev cargo xtask ci
```

The second command prints `ID=azurelinux`, a `VERSION_ID` that starts with `4`, and `dev`. The last command runs every check with the network off and exits with status 0 when they pass. To remove what these commands created, run `podman volume rm azure-double-workspace azure-double-registry azure-double-advisory-dbs` and `podman image rm azure-double-dev`.
