#!/usr/bin/env bash
# Says whether a change can affect the release artifacts, as `run=true` or `run=false`.
#
#   bash xtask/ci/artifact-scope.sh <event>
#
# Run it in a checkout of the commit under test. On a pull request that commit is GitHub's merge
# commit, so its first parent is the base and the diff against it is the pull request's change.
# The artifacts hold the code, the build files, the license and the images' recipes, so only a
# pull request that changes nothing but files under docs/ and Markdown files can leave them alone.
# Every other event, and any change that lists no file or any other file, answers `run=true`.
set -euo pipefail

event=$1
run=true
if [[ $event == pull_request ]]; then
  # The list is read into a variable first: with `pipefail`, `grep -q` ending the pipe early
  # could fail `git diff` and answer `run=false` for a change that holds code. Only a count of
  # exactly 0 other files answers `run=false`, so a failing grep answers `run=true`.
  # --no-renames lists both paths of a renamed file, so a shipped file renamed into docs/ or to
  # a Markdown name still counts as a change to a file that isn't documentation.
  changed=$(git diff --no-renames --name-only HEAD^1 HEAD)
  others=$(grep -cv -e '^docs/' -e '\.md$' <<<"$changed" || true)
  if [[ $others == 0 ]]; then
    run=false
  fi
fi
echo "run=$run"
