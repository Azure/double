#!/bin/sh
# Prints the two build arguments that every Containerfile in the repository takes, one
# NAME=value line each, read from the files that pin them:
#
#   AZURE_LINUX_IMAGE  the Azure Linux base image in xtask/ci/azure-linux-image
#   RUST_TOOLCHAIN     the channel in rust-toolchain.toml
#
# Pass the output to `podman build --build-arg-file`. The release workflow appends it to
# GITHUB_OUTPUT, which takes the same format. With a path, the script writes the lines to that
# file instead of printing them. It fails when either value is missing.
set -eu

root=$(dirname "$0")/../..
image=$(cat "$root/xtask/ci/azure-linux-image")
channel=$(sed -n 's/^channel *= *"\([^"]*\)" *$/\1/p' "$root/rust-toolchain.toml")
if [ -z "$image" ] || [ -z "$channel" ]; then
    echo "xtask/ci/azure-linux-image or the channel in rust-toolchain.toml is empty" >&2
    exit 1
fi
lines=$(printf 'AZURE_LINUX_IMAGE=%s\nRUST_TOOLCHAIN=%s' "$image" "$channel")
if [ $# -gt 0 ]; then
    printf '%s\n' "$lines" > "$1"
else
    printf '%s\n' "$lines"
fi
