#!/usr/bin/env bash
# Prepares a Podman machine's own Linux user to run the acceptance check, so cargo and rootless
# Podman run side by side in the machine, as they do on the CI engine host. It installs rustup
# and the toolchain in rust-toolchain.toml under the user's home, with no system package and no
# sudo. The machine has no C compiler, and Rust links through one, so when none is on PATH the
# script also installs Zig under the user's home, with `cc` and `ar` commands that run `zig cc`
# and `zig ar` in a directory of their own, which the user adds to PATH. It never writes a
# command into a directory that already holds the user's programs.
#
# Run it from a checkout inside the machine, as the machine's user. Running it again installs
# only what is missing. It reads and writes no Cargo configuration file, so crates come from
# whatever registry the user's Cargo settings name.
set -euo pipefail

ZIG_VERSION=0.17.1
# The checksums without a suffix are those of the x86_64 downloads. Only x86_64 is tested.
ZIG_SHA256=3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a
ZIG_AARCH64_SHA256=a1546d5646eb184437918d6635ca6b762a0e889eac09cef720ee7a1ed3fe7795
# The first line of each command this script writes, so a later run can tell them apart from a
# C compiler the system provides.
SHIM_MARK='# Written by factory/checks/acceptance/podman-machine.sh'

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
# prepare.sh defines the rustup pins, download, and machine, and runs no step when sourced.
# shellcheck source=../../../xtask/ci/prepare.sh
source "$root/xtask/ci/prepare.sh"

# Installs rustup with the pinned rustup-init unless the user already has it.
rustup_install() {
  local bin=$1 arch=$2 sha256=$RUSTUP_SHA256 downloads
  if [[ -x $bin/rustup ]]; then
    echo "rustup is already installed in $bin."
    return
  fi
  if [[ $arch == aarch64 ]]; then
    sha256=$RUSTUP_AARCH64_SHA256
  fi
  downloads=$(mktemp -d)
  download "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init" \
    "$downloads/rustup-init" "$sha256"
  chmod +x "$downloads/rustup-init"
  "$downloads/rustup-init" -y --no-modify-path --profile minimal --default-toolchain none
  rm -r "$downloads"
}

# Writes the command `name` into `bin` as `zig <tool>`. The cc crate names the Rust target with
# --target=, such as x86_64-unknown-linux-gnu, which Zig doesn't parse, so the command drops it;
# `tool` names the target as Zig spells it.
shim() {
  local bin=$1 name=$2 zig=$3 tool=$4
  printf '#!/bin/sh\n%s\nfor arg do\n  shift\n  case $arg in\n    --target=*) ;;\n    *) set -- "$@" "$arg" ;;\n  esac\ndone\nexec "%s" %s "$@"\n' \
    "$SHIM_MARK" "$zig" "$tool" > "$bin/$name.new"
  chmod 755 "$bin/$name.new"
  mv "$bin/$name.new" "$bin/$name"
}

# Installs Zig, and the cc and ar commands in its own bin directory, unless a C compiler that this
# script didn't write is on PATH.
linker() {
  local data=$1 arch=$2 found sha256=$ZIG_SHA256 dir downloads
  found=$(command -v cc || true)
  if [[ -n $found ]] && ! grep -qxF "$SHIM_MARK" "$found"; then
    echo "Linking with the C compiler at $found."
    return
  fi
  dir=$data/zig-$ZIG_VERSION
  if [[ -x $dir/zig ]]; then
    echo "Zig $ZIG_VERSION is already installed in $dir."
  else
    if [[ $arch == aarch64 ]]; then
      sha256=$ZIG_AARCH64_SHA256
    fi
    downloads=$(mktemp -d)
    download "https://ziglang.org/download/$ZIG_VERSION/zig-$arch-linux-$ZIG_VERSION.tar.xz" \
      "$downloads/zig.tar.xz" "$sha256"
    mkdir -p "$downloads/zig" "$(dirname "$dir")"
    tar xJf "$downloads/zig.tar.xz" -C "$downloads/zig" --strip-components=1
    mv "$downloads/zig" "$dir"
    rm -r "$downloads"
  fi
  mkdir -p "$data/bin"
  shim "$data/bin" cc "$dir/zig" "cc -target $arch-linux-gnu"
  shim "$data/bin" ar "$dir/zig" ar
  echo "Add $data/bin to PATH to link with Zig."
}

install() {
  if [[ $(id -u) == 0 ]]; then
    echo "Run podman-machine.sh as the machine's own user, not as root." >&2
    return 1
  fi
  local bin=${CARGO_HOME:-$HOME/.cargo}/bin data=${XDG_DATA_HOME:-$HOME/.local/share}/azure-double arch
  arch=$(machine)
  rustup_install "$bin" "$arch"
  export PATH="$bin:$PATH"
  # Keeps the pinned rustup, which a toolchain install would otherwise replace with the newest.
  rustup set auto-self-update disable
  cd "$root"
  rustup toolchain install
  linker "$data" "$arch"
  rustc --version
  cargo --version
  podman --version
}

if [[ $# != 0 ]]; then
  echo "Usage: podman-machine.sh" >&2
  exit 2
fi
install
