#!/bin/bash
# Extracts the App Intents metadata the Shortcuts app reads, into <output>/Metadata.appintents.
# Xcode does this for its own targets only; the compiler flags and the metadata processor's
# arguments follow Bazel's rules_swift and rules_apple (app_intents.bzl), which do the same
# outside Xcode.
#
# usage: metadata.sh <output directory> <bundle identifier> [target triple]

set -euo pipefail

output="$1"
bundle_id="$2"
minimum="15.0"
triple="${3:-arm64-apple-macosx$minimum}"
module="LibrelogIntents"

here="$(cd "$(dirname "$0")" && pwd)"
developer="$(xcode-select -p)"
sdk="$(xcrun --sdk macosx --show-sdk-path)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

find "$here/swift-lib/src" -name '*.swift' | sort > "$work/sources"
sources=()
while IFS= read -r source; do sources+=("$source"); done < "$work/sources"

xcrun swiftc -c -parse-as-library -whole-module-optimization \
  -module-name "$module" -target "$triple" -sdk "$sdk" -swift-version 5 \
  -emit-const-values-path "$work/$module.swiftconstvalues" \
  -Xfrontend -const-gather-protocols-file -Xfrontend "$here/const-protocols.json" \
  -o "$work/$module.o" "${sources[@]}"
echo "$work/$module.swiftconstvalues" > "$work/constvalues"

mkdir -p "$output"
rm -rf "$output/Metadata.appintents"
log="$(xcrun appintentsmetadataprocessor \
  --binary-file "$work/$module.o" \
  --module-name "$module" \
  --output "$output" \
  --sdk-root "$sdk" \
  --toolchain-dir "$developer/Toolchains/XcodeDefault.xctoolchain" \
  --platform-family macOS \
  --deployment-target "$minimum" \
  --target-triple "$triple" \
  --compile-time-extraction \
  --xcode-version "$(xcodebuild -version | awk '/Build version/ {print $3}')" \
  --bundle-identifier "$bundle_id" \
  --source-file-list "$work/sources" \
  --swift-const-vals-list "$work/constvalues" 2>&1)" || { echo "$log" >&2; exit 1; }
echo "$log"

# The processor can succeed without writing anything.
"$here/check-metadata.sh" "$output/Metadata.appintents"
