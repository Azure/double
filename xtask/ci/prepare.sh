#!/usr/bin/env bash
# Prepares an Azure Linux 4 container to run `cargo xtask ci`. The CI workflow, the release
# workflow, and isolated runs all prepare with this script, so they share these pins.
#
#   system  Installs the system packages. Runs as root.
#   tools   Installs rustup, the toolchain in rust-toolchain.toml, and cargo-deny, then fetches
#           the advisory database and the locked dependencies. Runs from the repository root.
#   musl    Builds the musl C library into Cargo's home and installs Rust's
#           x86_64-unknown-linux-musl target, for the static Linux executable. Runs after
#           tools, as the same user.
#
# Set PORTAL=false to skip Node.js and the portal's packages.
set -euo pipefail

RUSTUP_VERSION=1.29.3
RUSTUP_SHA256=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
CARGO_DENY_VERSION=0.22.3
CARGO_DENY_SHA256=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c
# Rust's x86_64-unknown-linux-musl target links its own copy of musl's C library, version 1.2.5
# in the toolchain that rust-toolchain.toml pins. The musl step builds the same version, so the C
# code in the dependencies compiles against the headers of the library it links. Update both
# together.
MUSL_VERSION=1.2.5
MUSL_SHA256=a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4

portal=${PORTAL:-true}

system() {
  local packages=(ca-certificates curl gcc git glibc-devel gzip make shadow-utils tar util-linux-script)
  if [[ $portal == true ]]; then
    packages+=(nodejs24 nodejs24-npm)
  fi
  tdnf install -y "${packages[@]}"
  tdnf clean all
}

# Each attempt allows 20 seconds to open the connection, and stops if the transfer stays below
# 1 byte per second for 60 seconds. curl can retry up to 5 times.
download() {
  curl --proto '=https' --tlsv1.2 --fail --silent --show-error --location \
    --connect-timeout 20 --speed-limit 1 --speed-time 60 --retry 5 --retry-all-errors \
    --output "$2" "$1"
  echo "$3  $2" | sha256sum --check --strict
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

tools() {
  local bin=${CARGO_HOME:-$HOME/.cargo}/bin
  local downloads
  downloads=$(mktemp -d)
  download "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/x86_64-unknown-linux-gnu/rustup-init" \
    "$downloads/rustup-init" "$RUSTUP_SHA256"
  chmod +x "$downloads/rustup-init"
  "$downloads/rustup-init" -y --no-modify-path --profile minimal --default-toolchain none
  export PATH="$bin:$PATH"
  rustup toolchain install
  rustc --version
  cargo clippy --version
  cargo fmt --version
  local deny=cargo-deny-$CARGO_DENY_VERSION-x86_64-unknown-linux-musl
  download "https://github.com/EmbarkStudios/cargo-deny/releases/download/$CARGO_DENY_VERSION/$deny.tar.gz" \
    "$downloads/deny.tar.gz" "$CARGO_DENY_SHA256"
  tar xzf "$downloads/deny.tar.gz" -C "$bin" --strip-components=1 "$deny/cargo-deny"
  rm -r "$downloads"
  cargo deny --version
  retry cargo deny fetch db
  cargo fetch --locked
  if [[ $portal == true ]]; then
    npm ci --prefix portal --ignore-scripts --no-audit --no-fund --no-update-notifier
  fi
}

# ring and aws-lc-sys compile C code. Rust's musl target brings musl's libc.a but not its headers,
# and the build machine's GNU C headers don't match musl, so the cc crate needs musl-gcc, which
# compiles against musl's own headers. Azure Linux has no musl package, so this builds it from
# the signed release source, pinned by checksum. The cc crate finds it on PATH under the name
# x86_64-linux-musl-gcc.
musl() {
  local home=${CARGO_HOME:-$HOME/.cargo}
  local build
  build=$(mktemp -d)
  download "https://musl.libc.org/releases/musl-$MUSL_VERSION.tar.gz" "$build/musl.tar.gz" "$MUSL_SHA256"
  tar xzf "$build/musl.tar.gz" -C "$build"
  (
    cd "$build/musl-$MUSL_VERSION"
    ./configure --prefix="$home/musl" --disable-shared
    make -j"$(nproc)" > /dev/null
    make install > /dev/null
  )
  rm -r "$build"
  mkdir -p "$home/bin"
  ln -sf "$home/musl/bin/musl-gcc" "$home/bin/x86_64-linux-musl-gcc"
  export PATH="$home/bin:$PATH"
  x86_64-linux-musl-gcc --version
  rustup target add x86_64-unknown-linux-musl
}

# xtask/tests/prepare_script.rs sources the script to test its functions, so the steps run
# only when the script runs as a program or from standard input, as CI runs it.
if [[ ${BASH_SOURCE[0]:-$0} != "$0" ]]; then
  return 0
fi
if [[ $# == 0 ]]; then
  echo "Usage: prepare.sh system|tools|musl..." >&2
  exit 2
fi
for step in "$@"; do
  case $step in
    system | tools | musl) "$step" ;;
    *)
      echo "Unknown step $step. Use system, tools, or musl." >&2
      exit 2
      ;;
  esac
done
