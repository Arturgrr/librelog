#!/bin/bash
# Writes the Metadata.appintents the Shortcuts app finds Librelog's actions in; the bundler puts
# it in Contents/Resources before signing.

set -euo pipefail

src_tauri="$(cd "$(dirname "$0")/.." && pwd)"
crate="$src_tauri/../../../crates/app-intents-macos"
output="$src_tauri/resources/app-intents"

if xcrun --find appintentsmetadataprocessor >/dev/null 2>&1; then
  "$crate/metadata.sh" "$output" "$1"
elif [[ -n "${CI:-}" ]]; then
  echo "error: appintentsmetadataprocessor needs Xcode" >&2
  exit 1
else
  # A local build with only the command line tools still bundles, without the actions.
  echo "warning: without Xcode, this build has no actions in the Shortcuts app" >&2
  mkdir -p "$output/Metadata.appintents"
fi
