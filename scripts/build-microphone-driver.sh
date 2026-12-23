#!/usr/bin/env bash
# Builds and signs the Core Audio driver of "Librelog Microphone"
# (crates/virtual-mic/driver) into the app's resources, for the bundle's
# Contents/Library.
#
# Signs with APPLE_SIGNING_IDENTITY (scripts/macos-signing-keychain.sh), or
# ad-hoc without it. Writes the signature's hash as
# LIBRELOG_MICROPHONE_DRIVER_CDHASH to $GITHUB_ENV, or prints it: build the app
# with it set, since the app installs only the driver with that hash.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source="$root/crates/virtual-mic/driver"
out="${1:-$root/apps/desktop/src-tauri/resources/microphone-driver}"
bundle="$out/LibrelogMicrophone.driver"

rm -rf "$bundle"
mkdir -p "$bundle/Contents/MacOS"
cp "$source/Info.plist" "$bundle/Contents/Info.plist"

# Librelog ships for Apple silicon only. 15.0 is the app's own minimum.
clang -std=c11 -O2 -Wall -Wextra -Werror \
  -bundle \
  -arch arm64 \
  -mmacosx-version-min=15.0 \
  -framework CoreAudio \
  -framework CoreFoundation \
  "$source/LibrelogMicrophoneDriver.c" \
  -o "$bundle/Contents/MacOS/LibrelogMicrophoneDriver"

codesign --force --sign "${APPLE_SIGNING_IDENTITY:--}" "$bundle" >&2
codesign --verify --deep --strict "$bundle" >&2

hash="$(codesign --display --verbose=4 "$bundle" 2>&1 | sed -n 's/^CDHash=//p')"
[[ "$hash" =~ ^[0-9a-f]{40}$ ]] || {
  echo "Could not read the driver's hash." >&2
  exit 1
}
if [[ -n "${GITHUB_ENV:-}" ]]; then
  echo "LIBRELOG_MICROPHONE_DRIVER_CDHASH=$hash" >> "$GITHUB_ENV"
else
  echo "LIBRELOG_MICROPHONE_DRIVER_CDHASH=$hash"
fi
