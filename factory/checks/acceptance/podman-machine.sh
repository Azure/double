#!/usr/bin/env bash
# Prepares a Podman machine's own Linux user to run the acceptance check, so cargo and rootless
# Podman run side by side in the machine, as they do on the CI engine host. It installs rustup
# and the toolchain in rust-toolchain.toml under the user's home, with no system package and no
# sudo. The machine has no C compiler, and Rust links through one, so when none is on PATH the
# script also installs Zig under the user's home, with `cc` and `ar` commands that run `zig cc`
# and `zig ar` in a directory of their own. It never writes a command into a directory that
# holds the user's programs.
#
# It ends by writing an env file that sets CARGO_HOME and RUSTUP_HOME to the homes it used and
# puts the selected tools on PATH; source it in each shell that runs the check. The workflow
# requires an x86-64 machine, the only one it is tested on.
#
# Run it from a checkout inside the machine, as the machine's user. Running it again downloads
# only what is missing. It reads and writes no Cargo configuration file, so crates come from
# whatever registry the user's Cargo settings name.
set -euo pipefail
# Command substitutions stop on a failed command too, as the rest of the script does. Bash 3.2,
# the system Bash on macOS, has no such option; there the script's substitutions still report a
# failed command's status, because each holds one command or checks the statuses itself.
shopt -s inherit_errexit 2>/dev/null || true

ZIG_VERSION=0.17.1
ZIG_SHA256=3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a
# The first line of each command this script writes, so a later run can tell them apart from a
# C compiler the system provides.
SHIM_MARK='# Written by factory/checks/acceptance/podman-machine.sh'

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
# prepare.sh defines the rustup pins and download, and runs no step when sourced.
# shellcheck source=../../../xtask/ci/prepare.sh
source "$root/xtask/ci/prepare.sh"

# Downloads with prepare.sh's `download`, which checks the checksum, in a shell of its own, so
# a failed transfer stops it even where the caller tests its status, and fails when either fails.
fetch() {
  bash -c 'set -euo pipefail; source "$1/xtask/ci/prepare.sh"; download "$2" "$3" "$4"' fetch "$root" "$@"
}

# Installs rustup with the pinned rustup-init unless the user already has it.
rustup_install() {
  local bin=$1 downloads
  if [[ -x $bin/rustup ]]; then
    echo "rustup is already installed in $bin."
    return
  fi
  downloads=$(mktemp -d)
  if ! fetch "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/x86_64-unknown-linux-gnu/rustup-init" \
    "$downloads/rustup-init" "$RUSTUP_SHA256"; then
    rm -r "$downloads"
    echo "The rustup-init download failed or didn't match its checksum, so nothing was installed." >&2
    return 1
  fi
  chmod +x "$downloads/rustup-init"
  "$downloads/rustup-init" -y --no-modify-path --profile minimal --default-toolchain none
  rm -r "$downloads"
}

# Prints its argument as one single-quoted shell word, for the files this script writes.
quote() {
  local quote="'" escaped="'\\''"
  printf "'%s'" "${1//$quote/$escaped}"
}

# Writes the command `name` into `bin` that runs `zig` with the remaining arguments first. The cc
# crate names the Rust target with --target=, such as x86_64-unknown-linux-gnu, which Zig doesn't
# parse, so the command drops it; the arguments name the target as Zig spells it.
shim() {
  local bin=$1 name=$2 word words
  shift 2
  words=
  for word; do
    words+="$(quote "$word") "
  done
  printf '#!/bin/sh\n%s\nfor arg do\n  shift\n  case $arg in\n    --target=*) ;;\n    *) set -- "$@" "$arg" ;;\n  esac\ndone\nexec %s"$@"\n' \
    "$SHIM_MARK" "$words" > "$bin/$name.new"
  chmod 755 "$bin/$name.new"
  mv "$bin/$name.new" "$bin/$name"
}

# Prints the first cc on PATH that this script didn't write, outside its own `shims` folder.
native_cc() {
  local shims=$1 dir
  local -a dirs
  IFS=: read -ra dirs <<< "$PATH"
  for dir in "${dirs[@]}"; do
    if [[ $dir != "$shims" && -x $dir/cc ]] && ! grep -qxF "$SHIM_MARK" "$dir/cc"; then
      echo "$dir/cc"
      return
    fi
  done
}

# Selects the C compiler. It keeps a native cc and removes the commands an earlier run wrote;
# with none, it installs Zig and the cc and ar commands in `data`/bin. Sets `zig_bin` to the
# folder to put on PATH, or to nothing for a native cc.
linker() {
  local data=$1 found dir downloads name
  zig_bin=
  found=$(native_cc "$data/bin")
  if [[ -n $found ]]; then
    echo "Linking with the C compiler at $found." >&2
    for name in cc ar; do
      if [[ -f $data/bin/$name ]] && grep -qxF "$SHIM_MARK" "$data/bin/$name"; then
        rm "$data/bin/$name"
      fi
    done
    return
  fi
  dir=$data/zig-$ZIG_VERSION
  if [[ -x $dir/zig ]]; then
    echo "Zig $ZIG_VERSION is already installed in $dir." >&2
  else
    downloads=$(mktemp -d)
    if ! fetch "https://ziglang.org/download/$ZIG_VERSION/zig-x86_64-linux-$ZIG_VERSION.tar.xz" \
      "$downloads/zig.tar.xz" "$ZIG_SHA256" >&2; then
      rm -r "$downloads"
      echo "The Zig download failed or didn't match its checksum, so Zig wasn't installed." >&2
      return 1
    fi
    mkdir -p "$downloads/zig" "$data"
    tar xJf "$downloads/zig.tar.xz" -C "$downloads/zig" --strip-components=1
    mv "$downloads/zig" "$dir"
    rm -r "$downloads"
  fi
  mkdir -p "$data/bin"
  shim "$data/bin" cc "$dir/zig" cc -target x86_64-linux-gnu
  shim "$data/bin" ar "$dir/zig" ar
  echo "Linking with Zig through $data/bin/cc." >&2
  zig_bin=$data/bin
}

install() {
  local uid
  uid=$(id -u)
  if [[ $uid == 0 ]]; then
    echo "Run podman-machine.sh as the machine's own user, not as root." >&2
    return 1
  fi
  local arch cargo_home=${CARGO_HOME:-$HOME/.cargo} rustup_home=${RUSTUP_HOME:-$HOME/.rustup} bin data=${XDG_DATA_HOME:-$HOME/.local/share}/azure-double path zig_bin
  arch=$(uname -m)
  if [[ $arch != x86_64 ]]; then
    echo "This workflow requires an x86-64 Podman machine; this machine is $arch." >&2
    return 1
  fi
  bin=$cargo_home/bin
  # The homes rustup and Cargo default to; the env file names them, so a shell without them set
  # still finds this toolchain.
  export CARGO_HOME=$cargo_home RUSTUP_HOME=$rustup_home
  rustup_install "$bin"
  export PATH="$bin:$PATH"
  # Keeps the pinned rustup, which a toolchain install would otherwise replace with the newest.
  rustup set auto-self-update disable
  cd "$root"
  rustup toolchain install
  linker "$data"
  path=${zig_bin:+$zig_bin:}$bin
  mkdir -p "$data"
  printf 'export CARGO_HOME=%s\nexport RUSTUP_HOME=%s\nexport PATH=%s:"$PATH"\n' \
    "$(quote "$cargo_home")" "$(quote "$rustup_home")" "$(quote "$path")" > "$data/env"
  export PATH="$path:$PATH"
  rustc --version
  cargo --version
  podman --version
  echo "Run this in each shell that runs the check: . $(quote "$data/env")"
}

if [[ $# != 0 ]]; then
  echo "Usage: podman-machine.sh" >&2
  exit 2
fi
install
