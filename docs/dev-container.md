# Use the dev container

The [dev container](https://containers.dev/) in [.devcontainer](../.devcontainer/devcontainer.json) is the supported development environment, and [Podman](https://podman.io/) is the container runtime. Its [Containerfile](../.devcontainer/Containerfile) starts from an [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/) 4 base image pinned by digest. It installs Git, `jq`, `script`, and the C compiler and linker from the Azure Linux package repositories, then the Rust toolchain pinned in [rust-toolchain.toml](../rust-toolchain.toml) with Clippy, rustfmt, the LLVM tools, and the `x86_64-pc-windows-gnu` target, the MinGW-w64 libraries for that target, and cargo-deny. The container runs as the `dev` account. To open the repository in it from Visual Studio Code, set the Dev Containers extension's `dev.containers.dockerPath` setting to `podman`; the extension then builds the image and runs `cargo fetch --locked`, `cargo deny fetch db`, and [cargo xtask hooks](xtask.md#cargo-xtask-hooks) once after it creates the container. The last command turns on the [pre-commit hook](local-checks.md#pre-commit-hook) for the clone, which the host shares, so a commit from the host runs the hook too and needs the Rust toolchain there. When the clone has a hook path or hook of its own, or the container can't reach its Git directory, the command changes nothing and the container is still created.

Provisioning and checking are separate. Building the image downloads the system packages, the toolchain, and cargo-deny. Fetching the locked crates and the advisory database into Cargo's home is the only other step that uses the network. [xtask/ci/prepare.sh](../xtask/ci/prepare.sh) retries the rustup and cargo-deny downloads and the advisory database fetch when the network fails. `cargo xtask ci` then runs with the network off. The Containerfile takes its base image and Rust toolchain as the `AZURE_LINUX_IMAGE` and `RUST_TOOLCHAIN` build arguments, with no default. [xtask/ci/build-args.sh](../xtask/ci/build-args.sh) prints both as `NAME=value` lines, read from [xtask/ci/azure-linux-image](../xtask/ci/azure-linux-image) and the channel in `rust-toolchain.toml`, for `podman build --build-arg-file`. The image records both as the labels `org.azure.double.base` and `org.azure.double.toolchain`. The acceptance check's [build image](../factory/checks/acceptance/README.md#build-image) mode doesn't trust them: before it uses the image, it checks that the pinned base image's layers begin the image's layers and that the image's `rustc` reports the pinned toolchain. The dev container's `initializeCommand` runs the script through Git, which brings its own `sh` on Windows, and writes `.devcontainer/build-args`, which the build reads. The Contoso Expenses sample's dev container does the same from the sample folder. The [`dev_container_cli`](../xtask/tests/dev_container_cli.rs) test opens both dev containers with the [Dev Containers CLI](https://github.com/devcontainers/cli), as an editor does, in a scratch checkout with test pins. A stand-in for Podman records the build, and the test checks that the build reads the file that `initializeCommand` wrote, with the test pins, and builds the dev container's Containerfile from its context. It builds only with the `engine` feature of `xtask`, and fails when `DOUBLE_TEST_DEVCONTAINER_CLI` doesn't name the CLI. CI runs it in its `runtime (dev container CLI)` job. Run it with Node.js and npm:

```bash
npm ci --prefix xtask/tests/dev-container-cli
DOUBLE_TEST_DEVCONTAINER_CLI="$PWD/xtask/tests/dev-container-cli/node_modules/.bin/devcontainer" cargo test --locked -p xtask --features engine --test dev_container_cli
```

A build without the arguments fails at once. The Containerfile repeats the rustup and cargo-deny pins in [xtask/ci/prepare.sh](../xtask/ci/prepare.sh), the script that prepares the CI and release containers. The [Contoso Expenses sample's Containerfile](../samples/contoso-dotnet/.devcontainer/Containerfile) and the [acceptance tools image's Containerfile](../factory/checks/acceptance/Containerfile) repeat the same pins except cargo-deny's. `cargo xtask dev-container-pins` fails, naming the pin, when a copy differs from its source. The workspace tests run it, so `cargo xtask ci` fails too. Change a pin and its copies in the same commit. `INSTALL_CARGO_DENY=false` builds the image without cargo-deny, as the CI portal check does, and `cargo deny` then isn't in the image. To download crates through a mirror of crates.io, set `CARGO_REGISTRY_MIRROR` to the mirror's sparse index URL, such as `sparse+https://example.com/index/`, before opening the container, or pass it with `--build-arg` as below.

To build the image and run the checks from a terminal, run these commands from the repository root in Bash, or Git Bash with a running Podman machine on Windows. On Windows, the recipe converts host filenames and keeps Git Bash from rewriting the Linux paths passed to Podman. A Git bundle carries the current commit into the container, even if the commit is unpushed or the current directory is a linked worktree. The container checks out that exact commit in a workspace volume, so build output stays out of your working tree.

```bash
host_path() {
  if command -v cygpath >/dev/null 2>&1; then cygpath -am "$1"; else printf '%s\n' "$1"; fi
}
run_podman() { MSYS2_ARG_CONV_EXCL='*' podman "$@"; }
(
  set -e
  scratch=$(mktemp -d)
  trap 'rm -f "$scratch/build-args"; rmdir "$scratch"' EXIT
  sh xtask/ci/build-args.sh > "$scratch/build-args"
  build_args=$(host_path "$scratch/build-args")
  run_podman build --tag azure-double-dev --build-arg-file "$build_args" --build-arg "CARGO_REGISTRY_MIRROR=${CARGO_REGISTRY_MIRROR:-}" --file .devcontainer/Containerfile .devcontainer
  run_podman run --rm --network none azure-double-dev sh -c 'grep -E "^(ID|VERSION_ID)=" /etc/os-release && id -un'
  run_podman volume create --ignore azure-double-workspace
  run_podman volume create --ignore azure-double-registry
  run_podman volume create --ignore azure-double-advisory-dbs
)
```

Run the next block in the same Bash session only after provisioning exits with status 0. If provisioning fails, fix the error and rerun the first block before continuing. Rerun the first block if the container image inputs change. The next block stops if the transfer or dependency fetch fails and removes the temporary bundle when it exits.

```bash
(
  set -e
  commit=$(git rev-parse HEAD)
  bundle_dir=$(mktemp -d)
  trap 'rm -f "$bundle_dir/candidate.bundle"; rmdir "$bundle_dir"' EXIT
  git bundle create "$bundle_dir/candidate.bundle" HEAD
  chmod a+r "$bundle_dir/candidate.bundle"
  run_podman run --rm --mount "type=bind,source=$(host_path "$bundle_dir/candidate.bundle"),target=/candidate.bundle,readonly" --volume azure-double-workspace:/workspaces/double azure-double-dev sh -ec '
    cd /workspaces/double
    if test -d .git; then
      status=$(git status --porcelain)
      test -z "$status"
      git fetch --quiet /candidate.bundle HEAD
    else
      git clone --quiet --no-checkout /candidate.bundle .
    fi
    git checkout --quiet --detach "$1"
    test "$(git rev-parse HEAD)" = "$1"
  ' sh "$commit"
  set -- --volume azure-double-workspace:/workspaces/double --volume azure-double-registry:/home/dev/.cargo/registry --volume azure-double-advisory-dbs:/home/dev/.cargo/advisory-dbs --workdir /workspaces/double
  run_podman run --rm "$@" azure-double-dev sh -c 'cargo fetch --locked && cargo deny fetch db'
  run_podman run --rm --network none --env CARGO_NET_OFFLINE=true "$@" azure-double-dev sh -ec '
    test "$(git rev-parse HEAD)" = "$1"
    status=$(git status --porcelain)
    test -z "$status"
    cargo xtask ci
  ' sh "$commit"
)
```

The first `run_podman run` command prints `ID=azurelinux`, a `VERSION_ID` that starts with `4`, and `dev`. The check command runs with the network off and exits with status 0 when the checks pass. For the [pull request hook exception](../.github/instructions/pull-requests.instructions.md), use `cargo xtask lint` in place of `cargo xtask ci` and record the command, commit and result in the pull request description. Run the entire second block again after each change to the commit you mean to push. To remove the workspace, caches and image, run `podman volume rm azure-double-workspace azure-double-registry azure-double-advisory-dbs` and `podman image rm azure-double-dev`.

## Build the factory programs for Windows

[cargo xtask factory-windows](xtask.md#cargo-xtask-factory-windows) builds `runner.exe`, `agent-dispatch.exe`, `prompts.exe`, and `acceptance.exe` in this image, so a Windows machine needs only Podman and Git to get the factory programs. The image's Rust toolchain has the `x86_64-pc-windows-gnu` target. Rust publishes that target's MinGW-w64 libraries, such as `libmingwex.a` and `libgcc.a`, as the `rust-mingw` component for Windows machines only, so the Containerfile downloads the component's archive for the pinned toolchain from `static.rust-lang.org`, checks it against the SHA-256 that the `RUST_MINGW_SHA256` build argument pins for that toolchain, and copies only its `.a` libraries into the target's `self-contained` folder. It copies no DLL. The image sets `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER` to `rust-lld`, the linker the toolchain ships, and `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS` to `-C link-self-contained=yes`, so rustc passes those libraries to it. Some crates, such as `getrandom`, import Windows functions with `raw-dylib`, which makes rustc run `x86_64-w64-mingw32-dlltool`; that name is a link to the toolchain's `llvm-ar`, which acts as `dlltool` when it runs under a name that contains `dlltool`. A `RUSTFLAGS` variable replaces the target's flags, so leave it unset for this build.

Run these commands in PowerShell from the repository root. The first writes the build arguments with Git's `sh`, as the dev container's `initializeCommand` does. The second builds the image. The third builds the programs into the checkout's `target/factory-windows`, with Cargo's other build output in the container, and the last runs the runner.

```powershell
git -c "alias.dev-container-build-args=!sh xtask/ci/build-args.sh > .devcontainer/build-args" dev-container-build-args
podman build --tag azure-double-dev --build-arg-file .devcontainer/build-args --file .devcontainer/Containerfile .devcontainer
podman run --rm --volume "${PWD}:/workspaces/double" --workdir /workspaces/double --env CARGO_TARGET_DIR=/home/dev/target azure-double-dev cargo xtask factory-windows
.\target\factory-windows\runner.exe validate --workflow factory\workflows\service-build.yaml
```

The `podman run` command prints the path of each file it wrote, in the container's paths under `/workspaces/double/target/factory-windows`, and exits with status 0. The last command prints ``workflow `service-build` is valid:`` followed by the number of steps, and exits with status 0. Copy the four programs and `THIRD-PARTY-NOTICES.txt` together to the folder the runner runs from. The runner looks for a check program beside `runner.exe` before it searches `PATH`, as the [runner README](../factory/runner/README.md#run-to-completion) describes.
