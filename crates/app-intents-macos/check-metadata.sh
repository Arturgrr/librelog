#!/bin/bash
# Checks that a Metadata.appintents names every action the Swift source declares and, given the
# app's executable, that the types behind them were linked into it.
#
# usage: check-metadata.sh <Metadata.appintents> [executable]

set -euo pipefail

metadata="$1"
executable="${2:-}"
here="$(cd "$(dirname "$0")" && pwd)"

if [[ ! -s "$metadata/extract.actionsdata" ]]; then
  echo "error: $metadata has no extract.actionsdata" >&2
  exit 1
fi

if [[ -n "$executable" ]]; then
  symbols="$(mktemp)"
  trap 'rm -f "$symbols"' EXIT
  strings -a "$executable" > "$symbols"
fi

actions="$(sed -n 's/^struct \([A-Za-z]*\): AppIntent {$/\1/p' "$here/swift-lib/src/Intents.swift")"
for action in $actions; do
  if ! grep -q "\"$action\"" "$metadata/extract.actionsdata"; then
    echo "error: $action is missing from $metadata" >&2
    exit 1
  fi
  if [[ -n "$executable" ]] && ! grep -qx "$action" "$symbols"; then
    echo "error: $action is not in $executable" >&2
    exit 1
  fi
done
echo "The Shortcuts app gets:" $actions
