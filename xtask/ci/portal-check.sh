#!/usr/bin/env bash
# Runs the checks of the portal check image as four groups side by side.
#
#   bash xtask/ci/portal-check.sh <image> <log folder>
#
# The image's own command runs the same npm commands one after another. Each group here runs in a
# container of its own with no network. The management suite is two groups, because its
# accessibility file takes as long as all its other files together: one group runs that file, and
# the other lists every management test file and leaves that one out, so no file can go missing.
# Every line a group prints appears at once, with the group's name in front, so a group that hangs
# still shows how far it and the others came. The script prints the whole log of each failed group
# again at the end, and fails when any group failed.
set -euo pipefail

image=$1
logs=$2

names=(pages management accessibility extensions)
# shellcheck disable=SC2016 # The container's shell lists the files, not this one.
commands=(
  "npm run check:extensions-dist && npm run build && npm test"
  'npm run build && node --test --test-concurrency=1 $(ls tests/management/*.test.mjs | grep -v /accessibility.test.mjs)'
  "npm run build && node --test --test-concurrency=1 tests/management/accessibility.test.mjs"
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
