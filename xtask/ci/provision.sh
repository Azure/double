#!/usr/bin/env bash
# Provisions the container of an isolated run, `cargo xtask ci --runtime podman`.
#
#   system                   Installs the system packages and adds the dev user. Runs as root.
#   packages <commit> <tree> Installs the tools and the locked packages. Runs as dev in /build.
#                            Like crates, first gives each committed file the executable bit
#                            its commit records, which a copy from a host without file modes
#                            loses.
#   crates <commit> <tree>   Fetches the locked crates with the toolchain the image already has,
#                            and downloads no tool. Fails when the image lacks the toolchain
#                            RUSTUP_TOOLCHAIN names, or, without an input cache, when dev's
#                            Cargo settings, in the canonical form the acceptance check writes,
#                            don't replace crates.io with a source they define. With an input
#                            cache, also installs cargo-deny, the advisory database, and, unless
#                            PORTAL=false, the portal's npm packages from it. Runs as dev in
#                            /build.
#   fill-system              Downloads the system packages to /out for `cargo xtask input-cache`.
#                            Runs as root in a fresh container of the pinned image.
#   engine-client            Installs the remote engine client, named podman, for a container
#                            that drives the host's engine through its socket. Runs as root,
#                            after the system step.
#
# When the run mounts an input cache at /input-cache, the system, packages, and crates steps
# install the system packages, the remote engine client, the crates, and the portal's npm packages
# from it and from no registry, and the crates step also installs cargo-deny and the advisory
# database. Each fails naming each package the cache lacks. The engine-client step then checks
# that the system step installed the client from the cache.
#
# Exits 69 when the input cache or the image lacks something a step needs, or the cache holds a
# file it can't use, so the acceptance check can tell that from other failures.
set -euo pipefail

unavailable=69
cache=/input-cache
mounts=/proc/self/mountinfo
here=$(dirname "${BASH_SOURCE[0]}")
# shellcheck source=xtask/ci/prepare.sh
source "$here/prepare.sh"

missing() {
    echo "The input cache lacks $1. Fill it with cargo xtask input-cache <directory> $2 while a network is available. Run it from a checkout of the commit being provisioned, whose lock files may name more than another's." >&2
    exit "$unavailable"
}

# Whether the run mounted an input cache: a folder at $cache that holds files or is a mount.
# `podman commit` keeps the mount point in the image as an empty folder, which is no cache.
has_cache() {
    [[ -d $cache ]] || return 1
    [[ -z $(ls -A "$cache") ]] || return 0
    # The fifth field of a mountinfo row is the mount point. The fourth, the root of the mounted
    # subtree, can name the same path for a mount somewhere else.
    [[ -r $mounts ]] || return 1
    local mount_point
    while read -r _ _ _ _ mount_point _; do
        [[ $mount_point != "$cache" ]] || return 0
    done < "$mounts"
    return 1
}

# The remote engine client that the engine-client step installs.
engine_client_packages() {
    printf '%s\n' podman-remote
}

# The system packages and the remote engine client, which the cache keeps together.
cached_packages() {
    system_packages
    engine_client_packages
}

# Names the image, the machine, and the cached package list, so the cache keeps a separate list
# of downloads for each. The image is the pin's first line without a final CR or surrounding
# blanks, as build-args.sh reads it, so a checkout that ends the line with CRLF keys the same list
# as one that ends it with LF. The fill container holds only xtask/ci, so build-args.sh, which also
# reads rust-toolchain.toml, can't run there.
system_key() {
    local image
    IFS= read -r image < "$here/azure-linux-image" || true
    image=${image%$'\r'}
    image=${image#"${image%%[![:blank:]]*}"}
    image=${image%"${image##*[![:blank:]]}"}
    { printf '%s\n' "$image"; uname -m; cached_packages; } | sha256sum | cut -d' ' -f1
}

# Prints the keys of the system package lists that the cache holds, or "none".
held_system_keys() {
    local list held=()
    for list in "$cache"/system/*; do
        [[ ! -f $list ]] || held+=("${list##*/}")
    done
    if ((${#held[@]} > 0)); then
        echo "${held[*]}"
    else
        echo none
    fi
}

fill_system() {
    local packages=() package cache_dir
    while IFS= read -r package; do packages+=("$package"); done < <(cached_packages)
    mkdir -p /out/packages
    # Downloads what `tdnf install` would install here, so the cache holds the same packages that
    # a run with a network installs.
    cache_dir=$(mktemp -d)
    tdnf install -y --downloadonly --setopt=cachedir="$cache_dir" --setopt=keepcache=True "${packages[@]}"
    find "$cache_dir" -name '*.rpm' -exec cp -t /out/packages {} +
    rm -r "$cache_dir"
    system_key > /out/key
}

# Installs the packages that fill-system downloaded for this image, with every repository off,
# then checks that each system package is installed. The cache's list only names the downloads;
# each package must carry a valid signature from a key that the image keeps in /etc/pki/rpm-gpg,
# where its repositories' settings find their keys.
restore_system() {
    local index downloads sum file rpms packages package keys key checked
    key=$(system_key)
    index=$cache/system/$key
    [[ -f $index ]] || missing "the system packages of this image under key $key. The cache holds: $(held_system_keys)" system
    downloads=$(mktemp -d)
    while read -r sum file; do
        if [[ $file != *.rpm || $file == */* || $file == .* ]]; then
            echo "The input cache's list of system packages names $file, which isn't a package file." >&2
            exit "$unavailable"
        fi
        [[ -f $cache/sha256/$sum ]] || missing "system package $file" system
        cp "$cache/sha256/$sum" "$downloads/$file"
        echo "$sum  $downloads/$file" | sha256sum --check --strict --quiet || exit "$unavailable"
    done < "$index"
    keys=(/etc/pki/rpm-gpg/*)
    for key in "${keys[@]}"; do
        if [[ -f $key ]]; then
            rpmkeys --import "$key"
        fi
    done
    rpms=("$downloads"/*.rpm)
    if [[ -e ${rpms[0]} ]]; then
        for file in "${rpms[@]}"; do
            checked=$(rpmkeys --checksig -- "$file" 2>&1) || checked+=" (failed)"
            if [[ $checked != *": digests signatures OK" ]]; then
                echo "The input cache's system package ${file##*/} doesn't carry a valid signature from the image's repositories: ${checked#*: }. Fill the cache again with cargo xtask input-cache <directory> system." >&2
                exit "$unavailable"
            fi
        done
        tdnf install -y --disablerepo='*' "${rpms[@]}"
    fi
    rm -r "$downloads"
    packages=()
    while IFS= read -r package; do packages+=("$package"); done < <(system_packages)
    for package in "${packages[@]}"; do
        rpm -q --whatprovides "$package" >/dev/null || missing "system package $package" system
    done
}

# Checks each crate archive that Cargo.lock pins against its checksum there, then unpacks them into
# a directory source and points crates.io at it.
restore_crates() {
    local source=$HOME/.cargo/input-cache line name="" version="" sum actual crates=() crate
    # Parsed in bash because the images have no awk.
    while IFS= read -r line; do
        case $line in
            '[[package]]') name="" version="" ;;
            'name = "'*) name=${line#*\"} name=${name%\"} ;;
            'version = "'*) version=${line#*\"} version=${version%\"} ;;
            'checksum = "'*)
                sum=${line#*\"} sum=${sum%\"}
                crates+=("$name $version $sum")
                ;;
        esac
    done < Cargo.lock
    # Every archive matches Cargo.lock before any is unpacked.
    for crate in "${crates[@]}"; do
        read -r name version sum <<< "$crate"
        [[ -f $cache/sha256/$sum ]] || missing "crate $name $version" crates
        actual=$(sha256sum < "$cache/sha256/$sum")
        if [[ ${actual%% *} != "$sum" ]]; then
            echo "The input cache's archive of crate $name $version doesn't match the checksum in Cargo.lock. Fill the cache again with cargo xtask input-cache <directory> crates." >&2
            exit "$unavailable"
        fi
    done
    mkdir -p "$source"
    for crate in "${crates[@]}"; do
        read -r name version sum <<< "$crate"
        mkdir "$source/$name-$version"
        tar xzf "$cache/sha256/$sum" -C "$source/$name-$version" --strip-components=1
        cargo_checksums "$source/$name-$version" "$sum" > "$source/$name-$version/.cargo-checksum.json"
    done
    printf '[source.crates-io]\nreplace-with = "input-cache"\n\n[source.input-cache]\ndirectory = "%s"\n' \
        "$source" > "$HOME/.cargo/config.toml"
}

# Where cargo-deny keeps the advisory database that deny.toml's default URL names, in Cargo's home.
# The name ends with cargo-deny's hash of that URL.
ADVISORY_DB=advisory-dbs/advisory-db-3157b0e258782691

# Installs the pinned cargo-deny release for the machine and the advisory database from the cache.
# The release archive must match its checksum in prepare.sh, and the database archive the
# checksum that the cache's advisory-db file records when `cargo xtask input-cache` filled it.
restore_deny() {
    local deny sum db=$HOME/.cargo/$ADVISORY_DB
    read -r deny sum < <(cargo_deny_release)
    cached_file "$sum" "$deny" deny
    mkdir -p "$HOME/.cargo/bin"
    tar xzf "$cache/sha256/$sum" -C "$HOME/.cargo/bin" --strip-components=1 "$deny/cargo-deny"
    [[ -f $cache/advisory-db ]] || missing "the advisory database" deny
    read -r sum < "$cache/advisory-db" || true
    if [[ ! $sum =~ ^[0-9a-f]{64}$ ]]; then
        echo "The input cache's advisory-db file doesn't name an archive by its SHA-256. Fill the cache again with cargo xtask input-cache <directory> deny." >&2
        exit "$unavailable"
    fi
    cached_file "$sum" "the advisory database" deny
    rm -rf "$db"
    mkdir -p "$db"
    tar xzf "$cache/sha256/$sum" -C "$db"
    cargo deny --version
}

# Fails unless the cache holds the file with SHA-256 $1, which $2 names, from the cache's $3 part.
cached_file() {
    local actual
    [[ -f $cache/sha256/$1 ]] || missing "$2" "$3"
    actual=$(sha256sum < "$cache/sha256/$1")
    if [[ ${actual%% *} != "$1" ]]; then
        echo "The input cache's copy of $2 doesn't match its SHA-256. Fill the cache again with cargo xtask input-cache <directory> $3." >&2
        exit "$unavailable"
    fi
}

# Prints the .cargo-checksum.json of the unpacked crate in $1, as `cargo vendor` writes it: the
# SHA-256 of each file, which Cargo checks before it builds the crate, and the archive's, $2.
cargo_checksums() {
    local dir=$1 sums entry path first=true
    local -a files=()
    sums=$(mktemp)
    (
        shopt -s dotglob nullglob
        cd "$dir" || exit
        crate_files ""
        if ((${#files[@]} > 0)); then
            sha256sum --zero -- "${files[@]}"
        fi
    # Bash 3.2 ignores `set -e` for a failed subshell, which would leave the list empty.
    ) > "$sums" || return
    printf '{"files":{'
    while IFS= read -r -d '' entry; do
        path=${entry#*  }
        path=${path//\\/\\\\}
        path=${path//\"/\\\"}
        [[ $first == true ]] || printf ','
        first=false
        printf '"%s":"%s"' "$path" "${entry%%  *}"
    done < "$sums"
    rm "$sums"
    printf '},"package":"%s"}' "$2"
}

# Adds the regular files under the folder $1, empty or ending in a slash, to the caller's `files`.
# Recurses itself because macOS's Bash 3.2 has no globstar.
crate_files() {
    local path
    for path in "$1"*; do
        if [[ -L $path ]]; then
            continue
        elif [[ -d $path ]]; then
            crate_files "$path/"
        elif [[ -f $path && $path != .cargo-checksum.json ]]; then
            files+=("$path")
        fi
    done
}

# Points each locked npm package that installs on this machine at its tarball in the cache, so
# npm ci installs offline. npm checks each tarball against the integrity in the lockfile.
restore_npm() {
    local tarballs=$HOME/.cache/input-cache-npm
    mkdir -p "$tarballs"
    node - "$cache" "$tarballs" portal/package-lock.json <<'EOF' || exit
const fs = require("fs");
const crypto = require("crypto");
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
const corrupt = [];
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
  const bytes = fs.readFileSync(blob);
  if (crypto.createHash(algorithm).update(bytes).digest("base64") !== digest) {
    corrupt.push(`${name}@${entry.version}`);
    continue;
  }
  const tarball = `${tarballs}/${count++}.tgz`;
  fs.writeFileSync(tarball, bytes);
  entry.resolved = `file:${tarball}`;
}
if (missing.length > 0) {
  console.error(`The input cache lacks ${missing.join(", ")}. Fill it with cargo xtask input-cache <directory> npm while a network is available. Run it from a checkout of the commit being provisioned, whose lock files may name more than another's.`);
  process.exit(69);
}
if (corrupt.length > 0) {
  console.error(`The input cache's tarball of npm package ${corrupt.join(", ")} doesn't match the integrity in portal/package-lock.json. Fill the cache again with cargo xtask input-cache <directory> npm.`);
  process.exit(69);
}
fs.writeFileSync(path, `${JSON.stringify(lock, null, 2)}\n`);
EOF
    export npm_config_offline=true
}

provision_system() {
    if has_cache; then
        restore_system
    else
        bash "$here/prepare.sh" system
    fi
    # An image built from .devcontainer/Containerfile already has the dev user.
    id dev >/dev/null 2>&1 || useradd --create-home dev
    install -d -o dev -g dev /home/dev/.cargo
    chown -R dev:dev /build
}

# Checks, without the network, that the image has the toolchain RUSTUP_TOOLCHAIN names. The
# acceptance check reads that channel from the committed rust-toolchain.toml as TOML and passes it
# in, so this script doesn't read rust-toolchain.toml itself.
installed_toolchain() {
    local channel=${RUSTUP_TOOLCHAIN:-}
    if [[ -z $channel ]]; then
        echo "Set RUSTUP_TOOLCHAIN to the channel rust-toolchain.toml pins." >&2
        exit 1
    fi
    if ! rustup run "$channel" rustc --version >/dev/null 2>&1; then
        echo "The image lacks the Rust toolchain $channel that rust-toolchain.toml pins. Build it from .devcontainer/Containerfile with the arguments xtask/ci/build-args.sh prints." >&2
        exit "$unavailable"
    fi
}

# Fails unless dev's Cargo settings replace crates.io, through `[source.crates-io] replace-with`,
# with a sparse registry they define, replace no other source, and set only [source],
# [registries], [registry], [http] and [net], so `cargo fetch` reaches only that registry and the
# crates it fetches stay usable once the settings are removed. A directory, local-registry, git,
# or git-index registry source is refused: only a sparse registry's cache can be linked under
# crates.io's name. The acceptance check reads the settings as TOML, checks the same rule, and
# copies them in rewritten in canonical form: standard table headers with bare keys,
# `key = value` lines, and no multi-line strings. This check reads only that form, so run
# directly it needs settings written that way; it refuses any other form.
configured_source() {
    local config=$HOME/.cargo/config.toml line section="" top name="" sparse=" " other=" "
    local header='^\[([A-Za-z0-9_.-]+)\]$'
    local tables=' source registries registry http net '
    local replacement='^replace-with = "([A-Za-z0-9_-]+)"$'
    local registry='^registry = ("sparse\+https?://([^"\\]|\\.)+"|'"'sparse\+https?://[^']+'"')$'
    local location='^(registry|directory|local-registry|git) = ("([^"\\]|\\.)+"|'"'[^']+'"')$'
    local discarded="Use an input cache for vendored crates, or settings in the canonical form the acceptance check writes."
    if [[ -f $config ]]; then
        # Read in bash because the images have no awk.
        while IFS= read -r line || [[ -n $line ]]; do
            if [[ $line =~ $header ]]; then
                section=${BASH_REMATCH[1]}
                if [[ $tables != *" ${section%%.*} "* ]]; then
                    echo "The Cargo settings set [$section], which the build image's cargo commands don't read; they may only choose where cargo fetch gets the locked crates. $discarded" >&2
                    exit 1
                fi
            elif [[ $line == '['* ]]; then
                # A header with a quoted key, such as a source named with a space, which can't
                # be the bare-named replacement.
                top=${line#\[} top=${top%%[.\]]*}
                if [[ $line == '[['* || $tables != *" $top "* ]]; then
                    echo "The Cargo settings set $line, which the build image's cargo commands don't read; they may only choose where cargo fetch gets the locked crates. $discarded" >&2
                    exit 1
                fi
                section=$top.?
            elif [[ -z $section && -n $line ]]; then
                echo "The Cargo settings hold $line outside the tables that choose where cargo fetch gets the locked crates. $discarded" >&2
                exit 1
            elif [[ $line == 'replace-with = '* && $section == source.* && $section != source.crates-io ]]; then
                echo "The Cargo settings replace the source ${section#source.}, but provisioning keeps only the replacement of crates.io. $discarded" >&2
                exit 1
            elif [[ $section == source.crates-io && $line =~ $replacement ]]; then
                name=${BASH_REMATCH[1]}
            elif [[ $section == source.* && $line =~ $registry ]]; then
                sparse+="$section "
            elif [[ $section == source.* && $line =~ $location ]]; then
                other+="$section "
            fi
        done < "$config"
    fi
    if [[ -z $name || $name == crates-io || ( $sparse != *" source.$name "* && $other != *" source.$name "* ) ]]; then
        echo "The Cargo settings don't replace crates.io with a source they define, so cargo fetch would reach crates.io. Name the source with [source.crates-io] replace-with, written in the canonical form the acceptance check writes, or use an input cache." >&2
        exit 1
    fi
    if [[ $sparse != *" source.$name "* || $other == *" source.$name "* ]]; then
        echo "The Cargo settings replace crates.io with $name, which isn't a sparse registry (registry = \"sparse+https://...\"). Provisioning removes the settings after cargo fetch, and only a sparse registry's crates stay usable offline. $discarded" >&2
        exit 1
    fi
}

# With dev's Cargo settings and no input cache, removes any registry cache the image already has,
# so the cache the fetch fills is the configured mirror's alone, and the link that names it
# crates.io's after the settings are removed can't pick another registry's.
fresh_registry() {
    if ! has_cache && [[ -f $HOME/.cargo/config.toml ]]; then
        rm -rf "$HOME/.cargo/registry"
    fi
}

# Gives each file of the tree $1 in the clone the executable bit its commit records. A copy from a
# host that keeps no file modes, such as Windows, gives every file one mode, so a tracked script
# couldn't run and a plain file would be executable. A listing that fails stops provisioning.
committed_modes() {
    local entry listing executable=() plain=()
    listing=$(mktemp)
    if ! git ls-tree -r -z --full-tree "$1" > "$listing"; then
        rm -f "$listing"
        echo "Git couldn't list the files of the committed tree $1, so provisioning can't give them the executable bits the commit records." >&2
        exit 1
    fi
    while IFS= read -r -d '' entry; do
        case ${entry%% *} in
            100755) executable+=("${entry#*$'\t'}") ;;
            100644) plain+=("${entry#*$'\t'}") ;;
        esac
    done < "$listing"
    rm -f "$listing"
    if ((${#executable[@]})); then
        printf '%s\0' "${executable[@]}" | xargs -0 chmod a+x --
    fi
    if ((${#plain[@]})); then
        printf '%s\0' "${plain[@]}" | xargs -0 chmod a-x --
    fi
}

# Installs the tools and fetches the locked packages, or with `crates` as $3, only fetches the
# locked crates with the toolchain the image has, from the input cache or the source dev's Cargo
# settings name.
provision_packages() {
    [[ $(git rev-parse HEAD) == "$1" && $(git rev-parse 'HEAD^{tree}') == "$2" ]]
    committed_modes "$2"
    export PATH="$HOME/.cargo/bin:$PATH"
    if has_cache; then
        restore_crates
        if [[ $portal == true ]]; then
            restore_npm
        fi
    fi
    if [[ ${3:-} == crates ]]; then
        # rustup installs no toolchain or component the image lacks.
        export RUSTUP_AUTO_INSTALL=0
        installed_toolchain
        has_cache || configured_source
        fresh_registry
        cargo fetch --locked
        # The build image runs the workspace tests, which need cargo-deny, the advisory database,
        # and the portal's packages. Only an input cache holds them.
        if has_cache; then
            restore_deny
            if [[ $portal == true ]]; then
                npm_packages portal
            fi
        fi
    else
        fresh_registry
        # The offline run includes the portal-assets step and the portal tests, which need the
        # installed dependencies.
        bash "$here/prepare.sh" tools
    fi
    if has_cache; then
        git checkout -- portal/package-lock.json
        rm -rf "$HOME/.cache/input-cache-npm"
    elif [[ -f $HOME/.cargo/config.toml ]]; then
        rm "$HOME/.cargo/config.toml"
        # Cargo keys sparse caches by registry URL. Keep the fetched crates usable
        # under the lockfile's crates.io source after removing the mirror settings.
        # fresh_registry emptied the registry, so each kind holds only the mirror's cache.
        local kind dir entry
        local -a mirror
        for kind in index cache src; do
            dir="$HOME/.cargo/registry/$kind"
            mirror=()
            for entry in "$dir"/*; do
                [[ -d $entry ]] && mirror+=("$entry")
            done
            if ((${#mirror[@]} > 1)); then
                echo "Cargo fetched into more than one registry cache in $dir: ${mirror[*]##*/}. Only the configured mirror's should be there." >&2
                exit 1
            elif ((${#mirror[@]} == 1)); then
                ln -s -- "${mirror[0]##*/}" "$dir/index.crates.io-1949cf8c6b5b557f"
            fi
        done
    fi
    cargo metadata --offline --locked --format-version 1 >/dev/null
}

# With an input cache, the system step installed the client from it with every repository off.
provision_engine_client() {
    local packages=() package
    while IFS= read -r package; do packages+=("$package"); done < <(engine_client_packages)
    if has_cache; then
        for package in "${packages[@]}"; do
            rpm -q --whatprovides "$package" >/dev/null || missing "system package $package" system
        done
    else
        tdnf install -y "${packages[@]}"
        tdnf clean all
    fi
    ln -sf /usr/bin/podman-remote /usr/local/bin/podman
}

main() {
    case ${1:-} in
        system) provision_system ;;
        packages) cd /build && provision_packages "$2" "$3" ;;
        crates) cd /build && provision_packages "$2" "$3" crates ;;
        fill-system) fill_system ;;
        engine-client) provision_engine_client ;;
        *)
            echo "Usage: provision.sh system|packages <commit> <tree>|crates <commit> <tree>|fill-system|engine-client" >&2
            exit 2
            ;;
    esac
}

# The tests source the script to run its functions, so the steps run only when the script runs
# as a program.
if [[ ${BASH_SOURCE[0]} != "$0" ]]; then
    return 0
fi
main "$@"
