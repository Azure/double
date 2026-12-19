#!/usr/bin/env bash
# Provisions the container of an isolated run, `cargo xtask ci --runtime podman`.
#
#   system                   Installs the system packages and adds the dev user. Runs as root.
#   packages <commit> <tree> Installs the tools and the locked packages. Runs as dev in /build.
#   fill-system              Downloads the system packages to /out for `cargo xtask input-cache`.
#                            Runs as root in a fresh container of the pinned image.
#
# When the run mounts an input cache at /input-cache, the system and packages steps install the
# system packages, the crates, and the portal's npm packages from it and from no registry, and
# fail naming each package the cache lacks.
set -euo pipefail

cache=/input-cache
here=$(dirname "${BASH_SOURCE[0]}")
# shellcheck source=xtask/ci/prepare.sh
source "$here/prepare.sh"

missing() {
    echo "The input cache lacks $1. Fill it with cargo xtask input-cache <directory> $2 while a network is available." >&2
    exit 1
}

# Names the image, the machine, and the system package list, so the cache keeps a separate list
# of downloads for each.
system_key() {
    { cat "$here/azure-linux-image"; uname -m; system_packages; } | sha256sum | cut -d' ' -f1
}

fill_system() {
    local packages
    mapfile -t packages < <(system_packages)
    mkdir -p /out/packages
    tdnf install -y --downloadonly --downloaddir /out/packages "${packages[@]}"
    system_key > /out/key
}

# Installs the packages that fill-system downloaded for this image, with every repository off,
# then checks that each system package is installed.
restore_system() {
    local index downloads sum file rpms packages package
    index=$cache/system/$(system_key)
    [[ -f $index ]] || missing "the system packages of this image" system
    downloads=$(mktemp -d)
    while read -r sum file; do
        [[ -f $cache/sha256/$sum ]] || missing "system package $file" system
        cp "$cache/sha256/$sum" "$downloads/$file"
        echo "$sum  $downloads/$file" | sha256sum --check --strict --quiet
    done < "$index"
    rpms=("$downloads"/*.rpm)
    if [[ -e ${rpms[0]} ]]; then
        tdnf install -y --disablerepo='*' "${rpms[@]}"
    fi
    rm -r "$downloads"
    mapfile -t packages < <(system_packages)
    for package in "${packages[@]}"; do
        rpm -q "$package" >/dev/null || missing "system package $package" system
    done
}

# Unpacks each crate that Cargo.lock pins into a directory source and points crates.io at it.
# Cargo checks each crate against the checksum in Cargo.lock, which .cargo-checksum.json repeats.
restore_crates() {
    local source=$HOME/.cargo/input-cache line name="" version="" sum
    mkdir -p "$source"
    # Parsed in bash because the images have no awk.
    while IFS= read -r line; do
        case $line in
            '[[package]]') name="" version="" ;;
            'name = "'*) name=${line#*\"} name=${name%\"} ;;
            'version = "'*) version=${line#*\"} version=${version%\"} ;;
            'checksum = "'*)
                sum=${line#*\"} sum=${sum%\"}
                [[ -f $cache/sha256/$sum ]] || missing "crate $name $version" crates
                mkdir "$source/$name-$version"
                tar xzf "$cache/sha256/$sum" -C "$source/$name-$version" --strip-components=1
                printf '{"files":{},"package":"%s"}' "$sum" > "$source/$name-$version/.cargo-checksum.json"
                ;;
        esac
    done < Cargo.lock
    printf '[source.crates-io]\nreplace-with = "input-cache"\n\n[source.input-cache]\ndirectory = "%s"\n' \
        "$source" > "$HOME/.cargo/config.toml"
}

# Points each locked npm package that installs on this machine at its tarball in the cache, so
# npm ci installs offline. npm checks each tarball against the integrity in the lockfile.
restore_npm() {
    local tarballs=$HOME/.cache/input-cache-npm
    mkdir -p "$tarballs"
    node - "$cache" "$tarballs" portal/package-lock.json <<'EOF' || exit 1
const fs = require("fs");
const [cache, tarballs, path] = process.argv.slice(2);
const lock = JSON.parse(fs.readFileSync(path, "utf8"));
const cpu = { x64: "x64", arm64: "arm64" }[process.arch] ?? process.arch;
const installs = (limit, value) => {
  if (!Array.isArray(limit)) return true;
  if (limit.includes(`!${value}`)) return false;
  const allowed = limit.filter((entry) => !entry.startsWith("!"));
  return allowed.length === 0 || allowed.includes(value);
};
const missing = [];
let count = 0;
for (const [key, entry] of Object.entries(lock.packages)) {
  if (!entry.integrity || entry.link || entry.inBundle) continue;
  if (!installs(entry.os, "linux") || !installs(entry.cpu, cpu) || !installs(entry.libc, "glibc")) continue;
  const name = entry.name ?? key.split("node_modules/").pop();
  const [algorithm, digest] = entry.integrity.split(/\s+/)[0].split(/-(.*)/s);
  const blob = `${cache}/${algorithm}/${Buffer.from(digest, "base64").toString("hex")}`;
  if (!fs.existsSync(blob)) {
    missing.push(`npm package ${name}@${entry.version}`);
    continue;
  }
  const tarball = `${tarballs}/${count++}.tgz`;
  fs.copyFileSync(blob, tarball);
  entry.resolved = `file:${tarball}`;
}
if (missing.length > 0) {
  console.error(`The input cache lacks ${missing.join(", ")}. Fill it with cargo xtask input-cache <directory> npm while a network is available.`);
  process.exit(1);
}
fs.writeFileSync(path, `${JSON.stringify(lock, null, 2)}\n`);
EOF
    export npm_config_offline=true
}

provision_system() {
    if [[ -d $cache ]]; then
        restore_system
    else
        bash "$here/prepare.sh" system
    fi
    useradd --create-home dev
    install -d -o dev -g dev /home/dev/.cargo
    chown -R dev:dev /build
}

provision_packages() {
    [[ $(git rev-parse HEAD) == "$1" && $(git rev-parse 'HEAD^{tree}') == "$2" ]]
    export PATH="$HOME/.cargo/bin:$PATH"
    if [[ -d $cache ]]; then
        restore_crates
        if [[ $portal == true ]]; then
            restore_npm
        fi
    fi
    # The offline run includes the portal-assets step and the portal tests, which need the
    # installed dependencies.
    bash "$here/prepare.sh" tools
    if [[ -d $cache ]]; then
        git checkout -- portal/package-lock.json
        rm -rf "$HOME/.cache/input-cache-npm"
    elif [[ -f $HOME/.cargo/config.toml ]]; then
        rm "$HOME/.cargo/config.toml"
        # Cargo keys sparse caches by registry URL. Keep the fetched crates usable
        # under the lockfile's crates.io source after removing the mirror settings.
        local kind dir mirror default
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
}

# xtask/tests/provision_script.rs sources the script to test its functions, so the steps run only
# when the script runs as a program.
if [[ ${BASH_SOURCE[0]} != "$0" ]]; then
    return 0
fi
case ${1:-} in
    system) provision_system ;;
    packages) cd /build && provision_packages "$2" "$3" ;;
    fill-system) fill_system ;;
    *)
        echo "Usage: provision.sh system|packages <commit> <tree>|fill-system" >&2
        exit 2
        ;;
esac
