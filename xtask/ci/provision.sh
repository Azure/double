#!/usr/bin/env bash
set -euo pipefail

if [[ $1 == system ]]; then
    bash /build/xtask/ci/prepare.sh system
    useradd --create-home dev
    install -d -o dev -g dev /home/dev/.cargo
    chown -R dev:dev /build
    exit
fi

[[ $1 == packages && $(git rev-parse HEAD) == "$2" && $(git rev-parse 'HEAD^{tree}') == "$3" ]]
export PATH="$HOME/.cargo/bin:$PATH"
cd /build
# The offline run includes the portal-assets step and the portal tests, which need the installed dependencies.
bash xtask/ci/prepare.sh tools
if [[ -f $HOME/.cargo/config.toml ]]; then
    rm "$HOME/.cargo/config.toml"
    # Cargo keys sparse caches by registry URL. Keep the fetched crates usable
    # under the lockfile's crates.io source after removing the mirror settings.
    for kind in index cache src; do
        dir="$HOME/.cargo/registry/$kind"
        mirror=("$dir"/*)
        default="$dir/index.crates.io-1949cf8c6b5b557f"
        if [[ -d ${mirror[0]} && ! -e $default ]]; then
            ln -s "$(basename "${mirror[0]}")" "$default"
        fi
    done
fi
cargo metadata --offline --locked --format-version 1 >/dev/null
