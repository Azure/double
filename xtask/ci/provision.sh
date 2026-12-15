#!/usr/bin/env bash
set -euo pipefail

if [[ $1 == system ]]; then
    tdnf install -y ca-certificates curl gcc git glibc-devel gzip nodejs24 nodejs24-npm shadow-utils tar util-linux-script
    tdnf clean all
    useradd --create-home dev
    install -d -o dev -g dev /home/dev/.cargo
    chown -R dev:dev /build
    exit
fi

[[ $1 == packages && $(git rev-parse HEAD) == "$2" && $(git rev-parse 'HEAD^{tree}') == "$3" ]]
export PATH="$HOME/.cargo/bin:$PATH"
cd "$HOME"
curl -fsSLo rustup-init https://static.rust-lang.org/rustup/archive/1.29.3/x86_64-unknown-linux-gnu/rustup-init
echo 'b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55  rustup-init' | sha256sum -c -
chmod +x rustup-init
./rustup-init -y --no-modify-path --default-toolchain none --profile minimal
rm rustup-init
archive=cargo-deny-0.22.3-x86_64-unknown-linux-musl
curl -fsSLo deny.tar.gz "https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.3/$archive.tar.gz"
echo 'f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c  deny.tar.gz' | sha256sum -c -
tar xzf deny.tar.gz -C .cargo/bin --strip-components=1 "$archive/cargo-deny"
rm deny.tar.gz
cd /build
rustup toolchain install
cargo fetch --locked
cargo deny fetch db
# The offline run includes the portal-assets step and the portal tests, which need the installed dependencies.
npm ci --prefix portal --ignore-scripts --no-audit --no-fund --no-update-notifier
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
