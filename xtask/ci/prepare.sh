#!/usr/bin/env bash
# Prepares an Azure Linux 4 container to run `cargo xtask ci`. The CI workflow, the release
# workflow, and isolated runs all prepare with this script, so they share these pins.
#
#   system  Installs the system packages. Runs as root.
#   tools   Installs rustup, the toolchain in rust-toolchain.toml, and cargo-deny, then fetches
#           the advisory database and the locked dependencies. Runs from the repository root.
#   musl    Builds the musl C library into Cargo's home and installs Rust's musl target for
#           the machine, x86_64-unknown-linux-musl or aarch64-unknown-linux-musl, for the
#           static Linux executable. Runs after tools, as the same user.
#   portal  Installs the portal's locked npm packages into portal/node_modules. Runs from the
#           repository root. The tools step runs it unless PORTAL=false, and the portal test
#           image runs it on its own, so every portal restore follows the same rule.
#   devops-client  Installs the locked npm packages of the Azure DevOps client scenarios into
#           tests/clients/azure-devops/node_modules. Runs from the repository root, with
#           Node.js already installed. The Coverage workflow runs it.
#
# The portal and devops-client steps restore from the public npm registry. Set NPM_REGISTRY to
# restore from another registry, such as a mirror; npm's own registry setting doesn't apply.
#
# The script runs on x86_64 and aarch64 machines, and downloads the tools for the machine's
# architecture.
#
# Set PORTAL=false to skip Node.js and the portal's packages.
# Set CI_TASK=verus for system and tools to install unzip and prepare the x86-64 proof.
set -euo pipefail

# The checksums without a suffix are those of the x86_64 downloads.
RUSTUP_VERSION=1.29.3
RUSTUP_SHA256=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
RUSTUP_AARCH64_SHA256=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282
CARGO_DENY_VERSION=0.22.3
CARGO_DENY_SHA256=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c
CARGO_DENY_AARCH64_SHA256=7058ed596d0c395c793f8b9da2a5f9c1701bcf80988bead0e3774b30fc15b68d
# Rust's musl targets each link their own copy of musl's C library, version 1.2.5 in the
# toolchain that rust-toolchain.toml pins. The musl step builds the same version, so the C
# code in the dependencies compiles against the headers of the library it links. Update both
# together.
MUSL_VERSION=1.2.5
MUSL_SHA256=a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4
PUBLIC_NPM_REGISTRY=https://registry.npmjs.org/

portal=${PORTAL:-true}

# Prints the system packages that the system step installs, one per line. xtask/ci/provision.sh
# reads the same list to fill and install from an input cache.
system_packages() {
  printf '%s\n' ca-certificates curl gcc git glibc-devel gzip jq make shadow-utils tar util-linux-script
  if [[ $portal == true ]]; then
    printf '%s\n' nodejs24 nodejs24-npm
  fi
  if [[ ${CI_TASK:-} == verus ]]; then
    printf '%s\n' unzip
  fi
}

system() {
  # Read without mapfile, which macOS's Bash 3.2 lacks; the tests run this step there.
  local packages=() package
  while IFS= read -r package; do packages+=("$package"); done < <(system_packages)
  retry tdnf install -y "${packages[@]}"
  tdnf clean all
}

# Each attempt allows 20 seconds to open the connection, and stops if the transfer stays below
# 1 byte per second for 60 seconds. curl can retry up to 5 times.
# DOWNLOAD_RETRIES and DOWNLOAD_CONNECT_TIMEOUT let a caller that has a fallback give up sooner.
download() {
  curl --proto '=https' --tlsv1.2 --fail --silent --show-error --location \
    --connect-timeout "${DOWNLOAD_CONNECT_TIMEOUT:-20}" --speed-limit 1 --speed-time 60 \
    --retry "${DOWNLOAD_RETRIES:-5}" --retry-all-errors \
    --output "$2" "$1" || return
  echo "$3  $2" | sha256sum --check --strict
}

# Prints the machine's architecture as Rust's target names spell it, x86_64 or aarch64, and
# fails on any other.
machine() {
  local arch
  arch=$(uname -m)
  case $arch in
    x86_64 | aarch64) echo "$arch" ;;
    *)
      echo "prepare.sh runs on x86_64 or aarch64, not $arch." >&2
      return 1
      ;;
  esac
}

# Runs a command up to 3 times, for fetches that have no retry of their own.
retry() {
  local attempt
  for attempt in 1 2 3; do
    if "$@"; then
      return 0
    fi
    if [[ $attempt -lt 3 ]]; then
      echo "Attempt $attempt of $* failed. Retrying in $((attempt * 10)) seconds." >&2
      sleep $((attempt * 10))
    fi
  done
  echo "$* failed 3 times." >&2
  return 1
}

# Prints the name of the pinned cargo-deny release archive for the machine, without its .tar.gz
# suffix, and the archive's SHA-256. xtask/ci/provision.sh installs the same archive from an input
# cache.
cargo_deny_release() {
  local arch sum=$CARGO_DENY_SHA256
  arch=$(machine)
  if [[ $arch == aarch64 ]]; then
    sum=$CARGO_DENY_AARCH64_SHA256
  fi
  echo "cargo-deny-$CARGO_DENY_VERSION-$arch-unknown-linux-musl $sum"
}

tools() {
  local bin=${CARGO_HOME:-$HOME/.cargo}/bin
  local arch downloads rustup_sha256=$RUSTUP_SHA256 deny deny_sha256
  arch=$(machine)
  if [[ $arch == aarch64 ]]; then
    rustup_sha256=$RUSTUP_AARCH64_SHA256
  fi
  read -r deny deny_sha256 < <(cargo_deny_release)
  downloads=$(mktemp -d)
  download "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init" \
    "$downloads/rustup-init" "$rustup_sha256"
  chmod +x "$downloads/rustup-init"
  "$downloads/rustup-init" -y --no-modify-path --profile minimal --default-toolchain none
  export PATH="$bin:$PATH"
  rustup toolchain install
  rustc --version
  cargo clippy --version
  cargo fmt --version
  download "https://github.com/EmbarkStudios/cargo-deny/releases/download/$CARGO_DENY_VERSION/$deny.tar.gz" \
    "$downloads/deny.tar.gz" "$deny_sha256"
  tar xzf "$downloads/deny.tar.gz" -C "$bin" --strip-components=1 "$deny/cargo-deny"
  rm -r "$downloads"
  cargo deny --version
  retry cargo deny fetch db
  cargo fetch --locked
  if [[ $portal == true ]]; then
    npm_packages portal
  fi
  if [[ ${CI_TASK:-} == verus ]]; then
    verus_tools
  fi
}

verus_tools() {
  if [[ $(machine) != x86_64 ]]; then
    echo "The pinned Verus release requires x86-64 Linux." >&2
    return 1
  fi
  local line version= checksum= manifest manifests=() listed
  while IFS= read -r line; do
    if [[ $line =~ ^[[:blank:]]*version[[:blank:]]*=[[:blank:]]*\"([[:alnum:].-]+)\" ]]; then
      version=${BASH_REMATCH[1]}
    elif [[ $line =~ ^[[:blank:]]*x86-linux-sha256[[:blank:]]*=[[:blank:]]*\"([[:xdigit:]]{64})\" ]]; then
      checksum=${BASH_REMATCH[1]}
    fi
  done < xtask/ci/verus.toml
  if [[ -z $version || -z $checksum ]]; then
    echo "Set version and x86-linux-sha256 in xtask/ci/verus.toml." >&2
    return 1
  fi
  local archive=verus-$version-x86-linux.zip
  download "https://github.com/verus-lang/verus/releases/download/release/$version/$archive" "$HOME/$archive" "$checksum"
  unzip -q "$HOME/$archive" -d "$HOME"
  rm "$HOME/$archive"
  # The checker lists the proofs' manifests, reading the pins as the offline check does, so every
  # proof that the check verifies gets its locked crates. The tools step has fetched the
  # workspace's crates by now, so xtask builds here.
  if ! listed=$(cargo xtask verus --list-manifests); then
    echo "cargo xtask verus --list-manifests failed, so preparation can't fetch the proofs' crates." >&2
    return 1
  fi
  while IFS= read -r manifest; do
    if [[ -n $manifest ]]; then manifests+=("$manifest"); fi
  done <<< "$listed"
  if [[ ${#manifests[@]} -eq 0 ]]; then
    echo "cargo xtask verus --list-manifests listed no proof." >&2
    return 1
  fi
  for manifest in "${manifests[@]}"; do
    retry cargo fetch --locked --manifest-path "$manifest"
  done
}

# Installs the locked npm packages of the folder $1.
npm_packages() {
  npm ci --prefix "$1" --registry="${NPM_REGISTRY:-$PUBLIC_NPM_REGISTRY}" \
    --ignore-scripts --no-audit --no-fund --no-update-notifier
}

# ring and aws-lc-sys compile C code. Rust's musl target brings musl's libc.a but not its headers,
# and the build machine's GNU C headers don't match musl, so the cc crate needs musl-gcc, which
# compiles against musl's own headers. Azure Linux has no musl package, so this builds it from
# the release source, pinned by checksum. When the download from musl.libc.org or its checksum
# fails, it downloads the same file from Debian's archive, which keeps musl's release tarball as
# its original source; the checksum proves the bytes are musl's. It builds for the machine's architecture, and
# the cc crate finds it on PATH under the name x86_64-linux-musl-gcc or aarch64-linux-musl-gcc.
musl() {
  local home=${CARGO_HOME:-$HOME/.cargo}
  local arch build
  arch=$(machine)
  build=$(mktemp -d)
  # musl.libc.org is often unreachable from the runners, and the default retries would wait about
  # two minutes before the fallback, so this download makes one short attempt.
  (
    DOWNLOAD_RETRIES=0
    DOWNLOAD_CONNECT_TIMEOUT=10
    download "https://musl.libc.org/releases/musl-$MUSL_VERSION.tar.gz" "$build/musl.tar.gz" "$MUSL_SHA256"
  ) ||
    download "https://deb.debian.org/debian/pool/main/m/musl/musl_$MUSL_VERSION.orig.tar.gz" \
      "$build/musl.tar.gz" "$MUSL_SHA256"
  tar xzf "$build/musl.tar.gz" -C "$build"
  (
    cd "$build/musl-$MUSL_VERSION"
    ./configure --prefix="$home/musl" --disable-shared
    make -j"$(nproc)" > /dev/null
    make install > /dev/null
  )
  rm -r "$build"
  mkdir -p "$home/bin"
  ln -sf "$home/musl/bin/musl-gcc" "$home/bin/$arch-linux-musl-gcc"
  export PATH="$home/bin:$PATH"
  "$arch-linux-musl-gcc" --version
  rustup target add "$arch-unknown-linux-musl"
}

# xtask/tests/prepare_script.rs sources the script to test its functions, so the steps run
# only when the script runs as a program or from standard input, as CI runs it.
if [[ ${BASH_SOURCE[0]:-$0} != "$0" ]]; then
  return 0
fi
if [[ $# == 0 ]]; then
  echo "Usage: prepare.sh system|tools|musl|portal|devops-client..." >&2
  exit 2
fi
for step in "$@"; do
  case $step in
    system | tools | musl) "$step" ;;
    portal) npm_packages portal ;;
    devops-client) npm_packages tests/clients/azure-devops ;;
    *)
      echo "Unknown step $step. Use system, tools, musl, portal, or devops-client." >&2
      exit 2
      ;;
  esac
done
