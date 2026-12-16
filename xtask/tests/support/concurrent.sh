#!/usr/bin/env bash
set -euo pipefail
runtime=${DOUBLE_TEST_RUNTIME:?set DOUBLE_TEST_RUNTIME=podman}
if [[ $runtime != podman ]]; then echo "expected DOUBLE_TEST_RUNTIME=podman, got $runtime" >&2; exit 2; fi
image=${DOUBLE_TEST_IMAGE:?set DOUBLE_TEST_IMAGE to a pinned local Azure Linux digest}
engine=$(command -v "$runtime")
port=$1
root=$PWD
rev=$(git rev-parse HEAD)
run() { "$XTASK" run --runtime "$runtime" "$@"; }
observer=$(run start)
dir="$root/target/hermetic/$observer/$(run create "$observer" directory evidence)"
declare -A pid
finish() {
    local rc=$?
    trap - EXIT
    set +e
    touch "$dir/release"
    for side in a b; do
        if [[ -v pid[$side] ]]; then wait "${pid[$side]}"; fi
        if [[ -f $dir/$side.log ]]; then
            echo "=== $side output ==="; cat "$dir/$side.log"
            if [[ $rc != 0 ]]; then
                id=$(sed -n 's/^Run ID: //p' "$dir/$side.log")
                if [[ -n $id ]]; then (cd "$dir/$side" && cargo xtask run cleanup "$id" --runtime "$runtime"); fi
            fi
        fi
        if [[ -f $dir/$side/.git ]]; then git worktree remove --force "$dir/$side" || rc=1; fi
    done
    run cleanup "$observer" || rc=1
    exit "$rc"
}
trap finish EXIT

# Only the observer inventories the host. Include absent paths in the snapshot.
hashes() {
    local path digest
    for path in /etc/containers /usr/share/containers "${XDG_CONFIG_HOME:-$HOME/.config}/containers" \
        /etc/ssl/certs /etc/ca-certificates.conf /usr/share/ca-certificates /usr/local/share/ca-certificates \
        /etc/pki/ca-trust /usr/share/pki/ca-trust-source; do
        if [[ -e $path || -L $path ]]; then
            digest=$(tar --sort=name --mtime=@0 --owner=0 --group=0 -C / -cf - "${path#/}" | sha256sum)
        else
            digest=absent
        fi
        printf '%s %s\n' "$path" "$digest"
    done
}
held() { local listening; listening=$(ss -H -ltn "sport = :$port"); [[ -n $listening ]]; echo "Held listener: $listening"; }
network=$(run create "$observer" network sentinel)
volume=$(run create "$observer" volume sentinel)
container=$(run reserve "$observer" container sentinel)
"$engine" run -d --pull=never --network none --name "$container" --label "org.azure.double.run=$observer" "$image" sleep infinity
sentinels() {
    local value
    for kind in container network volume; do
        value=$("$engine" "$kind" inspect "${!kind}" | jq -ce --arg k "$kind" --arg owner "$observer" '
          .[0] | {kind:$k,id:(.Id // .id // .Name),created:(.Created // .CreatedAt // .created),
          owner:((.Config.Labels // .Labels // .labels)["org.azure.double.run"])}
          | select((.id|length)>0 and (.created|length)>0 and .owner==$owner)')
        echo "$value"
    done
}
sentinels | tee "$dir/sentinels.before"
held
hashes | tee "$dir/hashes.before"
mkdir "$dir/bin"
# Rendezvous just before starting acceptance; every engine operation goes to the real engine.
cat > "$dir/bin/$runtime" <<'SH'
#!/usr/bin/env bash
set -eu
argv=("$@")
if [[ $1 == container && $2 == inspect ]]; then echo "${!#}" >> "$OBS/$SIDE.inspected"; fi
if [[ $1 == run && " $* " == *' --network none '* && " $* " == *' --workdir /build '* ]]; then
    while [[ $1 != --name ]]; do shift; done
    printf '%s\n' "$2" > "$OBS/$SIDE.next"; mv "$OBS/$SIDE.next" "$OBS/$SIDE.ready"
    until [[ -e $OBS/release ]]; do sleep 0.2; done
fi
exec "$REAL_ENGINE" "${argv[@]}"
SH
chmod +x "$dir/bin/$runtime"
for side in a b; do
    git worktree add --quiet --detach "$dir/$side" "$rev"
    (cd "$dir/$side"; [[ $(git rev-parse HEAD) == "$rev" ]]
     export PATH="$dir/bin:$PATH" OBS="$dir" SIDE="$side" REAL_ENGINE="$engine"
     # The doc step runs long enough for both acceptance containers to overlap.
     DOUBLE_TEST_CI_STEPS=fmt,doc exec timeout 35m cargo xtask ci --runtime "$runtime") >"$dir/$side.log" 2>&1 &
    pid[$side]=$!
done
while [[ ! -s $dir/a.ready || ! -s $dir/b.ready ]]; do
    kill -0 "${pid[a]}"; kill -0 "${pid[b]}"; sleep 1
done
touch "$dir/release"
overlap=false
while kill -0 "${pid[a]}" && kill -0 "${pid[b]}"; do
    if "$engine" container inspect "$(<"$dir/a.ready")" "$(<"$dir/b.ready")" 2>/dev/null |
        jq -ce 'map({id:.Id,name:.Name,running:.State.Running,owner:.Config.Labels["org.azure.double.run"],
                     network:.HostConfig.NetworkMode,mounts:(.Mounts|length)})
                | select(length==2 and all(.[]; .running and .network=="none" and .mounts==0))' > "$dir/overlap"; then
        cat "$dir/overlap"; overlap=true; break
    fi
    sleep 0.5
done
[[ $overlap == true ]]
held
for side in a b; do
    wait "${pid[$side]}"; unset "pid[$side]"
    id=$(sed -n 's/^Run ID: //p' "$dir/$side.log")
    versions="$dir/$side/target/hermetic/$id/manifest"
    latest=$(find "$versions" -maxdepth 1 -name '[0-9]*.json' -printf '%f\n' | sort -n | tail -n 1)
    file="$versions/${latest:?no saved manifest for $id}"
    echo "=== $side manifest ==="; cat "$file"; echo
    jq -e --arg id "$id" --arg r "$runtime" '.run==$id and .runtime==$r' "$file"
    jq -r '.resources[].name' "$file" | sort -u > "$dir/$side.names"
    jq -r '.resources[] | select(.port!=null) | .port.host' "$file" | sort -u > "$dir/$side.ports"
    jq -r '.resources[] | select(.kind=="container") | .name' "$file" | sort -u > "$dir/$side.containers"
    sort -u "$dir/$side.inspected" > "$dir/$side.seen"
    echo "=== $side inspected ==="; cat "$dir/$side.seen"; diff -u "$dir/$side.containers" "$dir/$side.seen"
    awk -v owner="$id" '$1=="Run" && $2=="inspection:" {print; if($(NF-1)!=owner) exit 1; n++} END {if(n!=2) exit 1}' "$dir/$side.log"
    # The run must reach the container with its step list: exactly fmt, then doc.
    grep -E '^(Runs [0-9]+ of |==> [a-z-]+: |all [0-9]+ steps passed$)' "$dir/$side.log" |
        sed -E 's/^(==> [a-z-]+):.*/\1/' > "$dir/$side.steps"
    printf '%s\n' 'Runs 2 of 11 steps.' '==> fmt' '==> doc' 'all 2 steps passed' |
        diff -u - "$dir/$side.steps"
    for kind in container network volume image; do
        args=(ls -q); if [[ $kind == container || $kind == image ]]; then args+=(-a); fi
        leftovers=$("$engine" "$kind" "${args[@]}" --filter "label=org.azure.double.run=$id")
        echo "$runtime $kind ${args[*]} --filter label=org.azure.double.run=$id: '$leftovers'"
        [[ -z $leftovers ]]
    done
done
for fields in names ports; do
    shared=$(comm -12 "$dir/a.$fields" "$dir/b.$fields"); echo "Shared $fields: '$shared'"; [[ -z $shared ]]
done
sentinels | tee "$dir/sentinels.after"; diff -u "$dir/sentinels.before" "$dir/sentinels.after"
held
hashes | tee "$dir/hashes.after"; diff -u "$dir/hashes.before" "$dir/hashes.after"
