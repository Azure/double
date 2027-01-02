//! The check of the local toolchain image that provisioning starts from, and the input cache
//! preflight that runs in it before the `rustc` probe.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::Value;

use crate::{Build, ENV, Failure, LABEL, Sources, TOOLCHAIN_IMAGE, dropped, ownership, podman};

/// What to do about a local toolchain image that the commit's pins don't accept.
const REBUILD: &str = "build it from .devcontainer/Containerfile with the arguments \
                       xtask/ci/build-args.sh prints";

/// The engine's description of the local image `image`, which the check never pulls.
fn inspect(image: &str) -> Option<Value> {
    let text = podman(&["image", "inspect", image]).ok()?;
    serde_json::from_str::<Value>(&text).ok()?.get(0).cloned()
}

/// The IDs of the layers of the image `data` describes, from its base up.
fn layers(data: &Value) -> Vec<String> {
    data["RootFS"]["Layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|layer| layer.as_str().map(str::to_owned))
        .collect()
}

/// The facts the engine reports of a local toolchain image that a commit's pins accept.
struct Verified {
    /// The image's ID, which no later tag can move.
    image: String,
    /// The Rust channel the commit pins.
    channel: String,
    /// The base image the commit pins.
    base: String,
    /// How many layers of the base image begin the image's layers.
    base_layers: usize,
}

/// The facts of the local `toolchain` image that the clone at `checkout`, of `commit`, pins.
///
/// Fails unless the layers of the base image the clone pins begin the image's layers.
fn verified(toolchain: &str, checkout: &Path, commit: &str) -> Result<Verified, Failure> {
    let data = inspect(toolchain).ok_or_else(|| {
        Failure::Environment(format!(
            "the image {toolchain} that {TOOLCHAIN_IMAGE} names isn't on this machine, and the \
             check pulls none: {REBUILD}"
        ))
    })?;
    let read = |file: &str| {
        fs::read_to_string(checkout.join(file)).map_err(|e| format!("{commit}:{file}: {e}"))
    };
    let pinned: toml::Table = toml::from_str(&read("rust-toolchain.toml")?)
        .map_err(|e| format!("{commit}:rust-toolchain.toml: {e}"))?;
    let channel = pinned["toolchain"]["channel"]
        .as_str()
        .ok_or_else(|| format!("{commit}:rust-toolchain.toml names no channel"))?
        .to_owned();
    let base = read("xtask/ci/azure-linux-image")?.trim().to_owned();
    let base_layers = inspect(&base).map(|data| layers(&data)).ok_or_else(|| {
        Failure::Environment(format!(
            "the base image {base} that commit {commit} pins isn't on this machine, and the \
             check pulls none: pull it, then {REBUILD}"
        ))
    })?;
    if base_layers.is_empty() || !layers(&data).starts_with(&base_layers) {
        return Err(Failure::Environment(format!(
            "the image {toolchain} isn't built on the base image {base} that commit {commit} \
             pins, because its layers don't begin with that image's: {REBUILD}"
        )));
    }
    let image = data["Id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("the engine reports no ID for {toolchain}"))?;
    Ok(Verified {
        image,
        channel,
        base,
        base_layers: base_layers.len(),
    })
}

/// The ID of the local `toolchain` image and the pinned channel, after checking from facts the engine reports that it
/// has the base image and Rust toolchain that the clone at `checkout`, of `commit`, pins: the
/// pinned base image's layers begin its layers, and its `rustc`, run without a network as `dev`
/// with the pinned channel, reports the pinned version. The check reads no label to decide,
/// because any image can carry one. The `rustc` container carries the run's label, and `build`
/// records it for cleanup before it starts. The provisioning log records the probe's command,
/// output, and exit status, and a line for each fact the check read.
/// With an input cache in `sources`, it first runs [`preflight`] in the image,
/// so a cache that lacks a committed input stops the check before the probe.
pub(crate) fn toolchain_image(
    toolchain: &str,
    checkout: &Path,
    commit: &str,
    sources: &Sources,
    build: &mut Build,
) -> Result<(String, String), Failure> {
    let id = build.id.clone();
    let Verified {
        image,
        channel,
        base,
        base_layers,
    } = verified(toolchain, checkout, commit)?;
    if let Some(cache) = sources.cache.as_deref() {
        preflight(&image, cache, checkout, commit, build)?;
    }
    let name = ownership::resource_name(&id, "container", "acceptance-rustc")?;
    let label = format!("{LABEL}={id}");
    let rustup = format!("RUSTUP_TOOLCHAIN={channel}");
    let mut run = vec![
        "run",
        "--pull=never",
        "--rm",
        "--network=none",
        "--name",
        &name,
        "--label",
        &label,
        "--user",
        "dev",
    ];
    run.extend(dropped());
    for var in [ENV[0], ENV[1], &rustup, "RUSTUP_AUTO_INSTALL=0"] {
        run.extend(["--env", var]);
    }
    run.extend([image.as_str(), "rustc", "--version"]);
    build.note(&format!(
        "Toolchain image: {toolchain} is {image}, whose layers begin with the {base_layers} \
         layers of the base image {base} that commit {commit} pins"
    ));
    build.track("container", &name);
    let version = build.step(&run).map_err(|e| {
        Failure::Environment(format!(
            "the image {toolchain} can't run the Rust toolchain {channel} that commit {commit} \
             pins: {e}"
        ))
    })?;
    if version.split_whitespace().nth(1) != Some(channel.as_str()) {
        return Err(Failure::Environment(format!(
            "the image {toolchain} runs {version}, and commit {commit} pins Rust {channel}: \
             {REBUILD}"
        )));
    }
    build.note(&format!(
        "Toolchain: {version}, the Rust {channel} that commit {commit} pins"
    ));
    Ok((image, channel))
}

/// The input cache preflight's script, which `bash -s` reads on its standard input in a container
/// whose working folder is the cache. It first copies the rest of its input, the fields that
/// [`preflight_input`] gives, to a file and reads each field from there, so bash never reads a
/// field as script. It sources the committed `provision.sh`, so the system package key comes from
/// the committed scripts and image pin and the engine's machine, with `PORTAL=true` and no
/// `CI_TASK`, as the system step runs from a cache. It checks only that each file is in the
/// cache: the system package list under that key, each package the list names, the remote engine
/// client included, and the archive of each locked crate. The provisioning steps check each
/// file's content. It names every missing item with the message and status of `provision.sh`'s
/// `missing`, after a line of its own that keeps the names off the line of the failed command.
/// It passes when the committed script lacks a function it calls, so provisioning checks the
/// cache as before.
const PREFLIGHT: &str = r#"{
set -euo pipefail
input=$(mktemp -d)
trap 'rm -rf "$input"' EXIT
cat > "$input/fields"
exec 3< "$input/fields"
for file in provision.sh prepare.sh azure-linux-image; do
    IFS= read -r -d '' -u 3 text
    printf '%s' "$text" > "$input/$file"
done
PORTAL=true
unset CI_TASK
source "$input/provision.sh"
cache=$PWD
if ! declare -F missing system_key held_system_keys > /dev/null; then
    exit 0
fi
status=0
preflight_report() {
    ((status != 0)) || echo "Before provisioning, the check found gaps in the input cache on the engine's host:" >&2
    (missing "$@") || status=$?
}
preflight_gaps() {
    local part=$1 text
    shift
    (($# > 0)) || return 0
    text=$(printf '%s, ' "$@")
    preflight_report "${text%, }" "$part"
}
gaps=()
key=$(system_key)
if [[ -f $cache/system/$key ]]; then
    while read -r sum file; do
        [[ $file != *.rpm || $file == */* || $file == .* ]] && continue
        [[ -f $cache/sha256/$sum ]] || gaps+=("system package $file")
    done < "$cache/system/$key"
    preflight_gaps system ${gaps[@]+"${gaps[@]}"}
else
    preflight_report "the system packages of this image under key $key. The cache holds: $(held_system_keys)" system
fi
gaps=()
while IFS= read -r -d '' -u 3 name && IFS= read -r -d '' -u 3 version \
    && IFS= read -r -d '' -u 3 sum; do
    [[ -f $cache/sha256/$sum ]] || gaps+=("crate $name $version")
done
preflight_gaps crates ${gaps[@]+"${gaps[@]}"}
exit "$status"
}
"#;

/// Runs the input cache preflight, [`PREFLIGHT`], in a container of the toolchain image `image`
/// with no network, the input cache mounted read-only from `cache` as its only mount, and the
/// input [`preflight_input`] reads from the clone at `checkout`, of `commit`, on its standard
/// input, so no committed input reaches its arguments, whatever its size. The container runs as
/// root, as the system step that first reads the cache does, carries the run's label, and removes
/// itself, and `build` records it for cleanup before it starts. The provisioning log records its
/// command, output, and exit status. It fails as [`Failure::Environment`] when the cache lacks an
/// input.
fn preflight(
    image: &str,
    cache: &str,
    checkout: &Path,
    commit: &str,
    build: &mut Build,
) -> Result<(), Failure> {
    let Some(input) = preflight_input(checkout, commit)? else {
        return Ok(());
    };
    let name = ownership::resource_name(&build.id, "container", "acceptance-preflight")?;
    let label = format!("{LABEL}={}", build.id);
    let mut run = vec![
        "run",
        "--pull=never",
        "--rm",
        "--network=none",
        "--interactive",
        "--name",
        &name,
        "--label",
        &label,
        "--user",
        "root",
    ];
    run.extend(dropped());
    run.extend([
        "--volume",
        cache,
        "--workdir",
        "/input-cache",
        image,
        "bash",
        "-s",
    ]);
    build.track("container", &name);
    build.fed(&run, &input)?;
    Ok(())
}

/// The input cache preflight's standard input: [`PREFLIGHT`], then, each ending with a NUL byte,
/// the committed `xtask/ci/provision.sh`, `xtask/ci/prepare.sh`, and `xtask/ci/azure-linux-image`
/// of the clone at `checkout`, of `commit`, then the name, version, and checksum of each crate
/// that its `Cargo.lock` locks with a checksum, once each, in the lock file's order, as the crates
/// step reads them. Nothing when the commit has no `provision.sh` to check the cache with. A lock
/// file that is missing or isn't TOML adds no crate, so the crates step fails on it as before.
fn preflight_input(checkout: &Path, commit: &str) -> Result<Option<Vec<u8>>, String> {
    let read = |file: &str| match fs::read(checkout.join(file)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{commit}:{file}: {e}")),
    };
    let Some(provision) = read("xtask/ci/provision.sh")? else {
        return Ok(None);
    };
    let mut fields = vec![provision];
    for file in ["xtask/ci/prepare.sh", "xtask/ci/azure-linux-image"] {
        fields.push(read(file)?.ok_or_else(|| format!("{commit}:{file} is missing"))?);
    }
    let lock = read("Cargo.lock")?.unwrap_or_default();
    let lock = std::str::from_utf8(&lock)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .unwrap_or_default();
    let mut seen = BTreeSet::new();
    let packages = lock.get("package").and_then(toml::Value::as_array);
    for package in packages.into_iter().flatten() {
        let field = |key: &str| package.get(key).and_then(toml::Value::as_str);
        let (Some(name), Some(version), Some(sum)) =
            (field("name"), field("version"), field("checksum"))
        else {
            continue;
        };
        if seen.insert((name, version, sum)) {
            fields.extend([name, version, sum].map(|text| text.as_bytes().to_vec()));
        }
    }
    if fields.iter().any(|field| field.contains(&0)) {
        return Err(format!(
            "commit {commit}'s provisioning scripts, image pin, or Cargo.lock hold a NUL byte, \
             which the input cache preflight can't pass on"
        ));
    }
    let mut input = PREFLIGHT.as_bytes().to_vec();
    for field in fields {
        input.extend(field);
        input.push(0);
    }
    Ok(Some(input))
}
