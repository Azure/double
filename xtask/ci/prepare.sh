#!/usr/bin/env bash
# Prepares an Azure Linux 4 container to run `cargo xtask ci`. The CI workflow, the release
# workflow, and isolated runs all prepare with this script, so they share these pins.
#
#   system  Installs the system packages. Runs as root.
#   tools   Installs rustup, the toolchain in rust-toolchain.toml, and cargo-deny, then fetches
#           the advisory database and the locked dependencies. Runs from the repository root.
#
# Set PORTAL=false to skip Node.js and the portal's packages.
set -euo pipefail

RUSTUP_VERSION=1.29.3
RUSTUP_SHA256=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
CARGO_DENY_VERSION=0.22.3
CARGO_DENY_SHA256=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c

portal=${PORTAL:-true}

system() {
  local packages=(ca-certificates curl gcc git glibc-devel gzip shadow-utils tar util-linux-script)
  if [[ $portal == true ]]; then
    packages+=(nodejs24 nodejs24-npm)
  fi
  tdnf install -y "${packages[@]}"
  tdnf clean all
}

download() {
  curl --proto '=https' --tlsv1.2 --fail --silent --show-error --location --output "$2" "$1"
  echo "$3  $2" | sha256sum --check --strict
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
  cargo deny fetch db
  cargo fetch --locked
  if [[ $portal == true ]]; then
    npm ci --prefix portal --ignore-scripts --no-audit --no-fund --no-update-notifier
  fi
}

if [[ $# == 0 ]]; then
  echo "Usage: prepare.sh system|tools..." >&2
  exit 2
fi
for step in "$@"; do
  case $step in
    system | tools) "$step" ;;
    *)
      echo "Unknown step $step. Use system or tools." >&2
      exit 2
      ;;
  esac
done
