#!/usr/bin/env bash
# Runs the checks of the portal check image as three groups side by side.
#
#   bash xtask/ci/portal-check.sh <image> <log folder>
#
# The image's own command runs the same npm commands one after another. Each group here runs in a
# container of its own with no network. Every line a group prints appears at once, with the group's
# name in front, so a group that hangs still shows how far it and the others came. The script
# prints the whole log of each failed group again at the end, and fails when any group failed.
set -euo pipefail

image=$1
logs=$2

names=(pages management extensions)
commands=(
  "npm run check:extensions-dist && npm run build && npm test"
  "npm run build && npm run test:management"
  "npm run build && npm run test:extensions"
)

group() {
  local name=$1 command=$2 line
  podman run --rm --pull=never --network none --user dev "$image" sh -ec "$command" 2>&1 |
    tee "$logs/portal-$name.log" |
    while IFS= read -r line; do printf '[%s] %s\n' "$name" "$line"; done
}

mkdir -p "$logs"
pids=()
for index in "${!commands[@]}"; do
  (group "${names[$index]}" "${commands[$index]}") &
  pids+=("$!")
done

failed=()
for index in "${!commands[@]}"; do
  if wait "${pids[$index]}"; then
    echo "The ${names[$index]} group passed."
  else
    echo "The ${names[$index]} group failed."
    failed+=("${names[$index]}")
  fi
done

for name in ${failed[@]+"${failed[@]}"}; do
  echo "::group::The $name group's log"
  cat "$logs/portal-$name.log"
  echo "::endgroup::"
done
[[ ${#failed[@]} -eq 0 ]]
