#!/bin/sh

logs=$(mktemp -d) || exit "$?"
trap 'rm -rf "$logs"' 0

for delay in 1 2 0; do
  status=0
  tdnf install "$@" >"$logs/stdout" 2>"$logs/stderr" || status=$?
  cat "$logs/stdout"
  cat "$logs/stderr" >&2

  if [ "$status" -eq 0 ] || [ "$delay" -eq 0 ] ||
    ! grep -Fq 'Status code: 429 for https://packages.microsoft.com/' "$logs/stdout" "$logs/stderr"; then
    exit "$status"
  fi
  sleep "$delay" || exit "$status"
done
