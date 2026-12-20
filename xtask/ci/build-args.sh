#!/bin/sh
# Prints the build arguments that the repository's Containerfiles take, one NAME=value line each,
# read from the files that pin them:
#
#   AZURE_LINUX_IMAGE  the Azure Linux base image in xtask/ci/azure-linux-image, which every
#                      Containerfile takes
#   RUST_TOOLCHAIN     toolchain.channel in rust-toolchain.toml, which the Containerfiles that
#                      install Rust take
#
# The files come from the checkout that holds this script, or from the checkout that the first
# argument names. The release workflow runs the script from its own revision against an older
# build commit, which has both files but not the script.
#
# Pass the output to `podman build --build-arg-file`. The release workflow appends it to
# GITHUB_OUTPUT, which takes the same format. The script fails when either value is missing.
# It uses only the shell, because it runs on hosts and in images that may have no awk or sed.
set -eu

root=${1:-$(dirname "$0")/../..}
toml=$root/rust-toolchain.toml
cr=$(printf '\r')
blank=' 	'

trim() {
    set -- "${1#"${1%%[!$blank]*}"}"
    printf '%s' "${1%"${1##*[!$blank]}"}"
}

# The channel is a one-line basic or literal string, as rustup writes it, in the [toolchain]
# table or as the dotted key toolchain.channel, with an optional comment after it.
quoted() {
    quote=$1 value=$2
    rest=${value#"$quote"}
    case $rest in
        *"$quote"*) ;;
        *) return 1 ;;
    esac
    string=${rest%%"$quote"*}
    after=$(trim "${rest#*"$quote"}")
    case $string in *\\*) return 1 ;; esac
    case $after in '' | '#'*) printf '%s' "$string" ;; *) return 1 ;; esac
}

channel=
table=
while IFS= read -r line || [ -n "$line" ]; do
    line=$(trim "${line%"$cr"}")
    case $line in
        '['*)
            table=${line#\[}
            table=$(trim "${table%%]*}")
            continue
            ;;
        *=*) ;;
        *) continue ;;
    esac
    key=$(trim "${line%%=*}")
    case $table:$key in
        toolchain:channel | :toolchain.channel) ;;
        *) continue ;;
    esac
    value=$(trim "${line#*=}")
    case $value in
        \"*) channel=$(quoted '"' "$value") || channel= ;;
        \'*) channel=$(quoted "'" "$value") || channel= ;;
        *) channel= ;;
    esac
    if [ -z "$channel" ]; then
        echo "$toml: toolchain.channel is not a one-line string: $value" >&2
        exit 1
    fi
done < "$toml"

image=
IFS= read -r image < "$root/xtask/ci/azure-linux-image" || true
image=$(trim "${image%"$cr"}")
if [ -z "$image" ]; then
    echo "$root/xtask/ci/azure-linux-image names no image" >&2
    exit 1
fi
if [ -z "$channel" ]; then
    echo "$toml sets no toolchain.channel" >&2
    exit 1
fi
printf 'AZURE_LINUX_IMAGE=%s\nRUST_TOOLCHAIN=%s\n' "$image" "$channel"
