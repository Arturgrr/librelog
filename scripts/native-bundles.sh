#!/usr/bin/env bash
# Builds and checks the packages of the native app (apps/native), which ships as
# a preview beside the current one: with its own id, name, files and updates.
# release.yaml's preview jobs run the same steps:
#
#   native-bundles.sh build                 the app
#   native-bundles.sh linux                 the deb and the RPM
#   native-bundles.sh appimage <AppImage>   the AppImage, which starts with the
#                                           runtime of the one that is given,
#                                           such as the release's own
#   native-bundles.sh macos                 the .app, the .dmg and the archive
#                                           that updates it
#   native-bundles.sh verify                what the packages of this system hold
#   native-bundles.sh smoke                 opens the app of the deb on a made-up
#                                           screen (Linux)
#   native-bundles.sh assets                prints the files a release uploads
#
# The server of the built-in models and the command-line tool come from
# `cargo xtask prepare-binaries`; WITHOUT_SIDECARS=1 packs the app without them. WITHOUT_VULKAN=1 keeps speech
# models on the processor, for a computer without the Vulkan SDK. Neither is for
# a release.
#
# With TAURI_SIGNING_PRIVATE_KEY what updates itself is signed for the updater;
# with REQUIRE_SIGNATURE=1, verify fails unless it is. With RPM_GPG_PRIVATE_KEY
# (and RPM_GPG_PASSPHRASE) the RPM is signed. APPLE_SIGNING_IDENTITY, which
# scripts/macos-signing-keychain.sh picks, signs the .app; ad-hoc without it.

. "$(dirname "$0")/bash-guard.sh"

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="$ROOT/apps/native"
# Icons, usage texts and entitlements are those of the current app.
SRC_TAURI="$ROOT/apps/desktop/src-tauri"
CONFIG="$SRC_TAURI/tauri.conf.json"
TARGET_DIR="${CARGO_TARGET_DIR:-$APP/target}"
BUNDLE_DIR="$TARGET_DIR/release/bundle"
STAGE="$BUNDLE_DIR/stage"

# As in apps/native/src/identity.rs. Taking the place of the current app
# (LIBRELOG_NATIVE_REPLACES) needs packages that replace its packages, which
# these are not.
ID=com.arturgrr.librelog.native
NAME="Librelog Native"
PROGRAM=librelog-native
SCHEME=librelog-native
unset LIBRELOG_NATIVE_REPLACES
SERVER=librelog-llama-server
CLI=librelog-cli

VERSION="$(jq -r .version "$ROOT/apps/desktop/package.json")"
PACKAGE_VERSION="$(node "$ROOT/scripts/release.mjs" linux-package-version "$VERSION")"
DESCRIPTION="$(jq -r .bundle.shortDescription "$CONFIG")"
HOMEPAGE="$(jq -r .bundle.homepage "$CONFIG")"
LICENSE="$(jq -r .bundle.license "$CONFIG")"
# The current app's updater looks for `_amd64.AppImage` and
# `_aarch64.app.tar.gz`, and these must never match.
LINUX_FILE="$BUNDLE_DIR/librelog-native-preview-$VERSION-linux-x86_64"
MACOS_FILE="$BUNDLE_DIR/librelog-native-preview-$VERSION-macos-aarch64"
MACOS_APP="$BUNDLE_DIR/macos/$NAME.app"

# Beside each other, because the app looks for its sidecars there. A folder of
# its own, because the current app's packages own those names in /usr/bin.
LIB="/usr/lib/$PROGRAM"
DESKTOP_FILE="/usr/share/applications/$ID.desktop"
ICON="/usr/share/icons/hicolor/512x512/apps/$ID.png"

fail() {
  echo "::error::$*" >&2
  exit 1
}

build() {
  local features=()
  if [[ "$(uname -s)" == Linux ]]; then
    if [[ "${WITHOUT_VULKAN:-}" != 1 ]]; then
      features=(--features anlg-local-stt-engine/gguf-vulkan)
    fi
    # As in linux-bundles.sh: the app carries its own OpenSSL.
    local libs
    libs="/usr/lib/$(gcc -dumpmachine)"
    [[ -f "$libs/libssl.a" && -f "$libs/libcrypto.a" ]] ||
      fail "$libs has no static OpenSSL to link into the app (install libssl-dev)"
    export OPENSSL_STATIC=1 OPENSSL_LIB_DIR="$libs" OPENSSL_INCLUDE_DIR=/usr/include/openssl
  else
    export MACOSX_DEPLOYMENT_TARGET
    MACOSX_DEPLOYMENT_TARGET="$(jq -r .bundle.macOS.minimumSystemVersion "$CONFIG")"
  fi
  (cd "$APP" && cargo build --release --locked "${features[@]+"${features[@]}"}")
}

sidecars() {
  local triple="$1" to="$2" from
  if [[ "${WITHOUT_SIDECARS:-}" == 1 ]]; then
    echo "Packing without $SERVER and $CLI."
    return
  fi
  for from in "$SRC_TAURI/binaries/$SERVER" "$SRC_TAURI/resources/cli/$CLI"; do
    [[ -f "$from-$triple" ]] || fail "$from-$triple is missing: run cargo xtask prepare-binaries"
    install -m 0755 "$from-$triple" "$to/$(basename "$from")"
  done
}

licenses() {
  local to="$1" from name
  while IFS=$'\t' read -r from name; do
    mkdir -p "$to/$(dirname "$name")"
    install -m 0644 "$SRC_TAURI/$from" "$to/$name"
  done < <(jq -r '.bundle.resources | to_entries[]
    | select(.value | startswith("licenses/"))
    | [.key, (.value | ltrimstr("licenses/"))] | @tsv' "$CONFIG")
}

sign_for_updates() {
  rm -f "$1.sig"
  if [[ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]]; then
    (cd "$ROOT" && pnpm -F @anlg/desktop tauri signer sign "$1")
  fi
}

# The files of every Linux package, as they are on the computer.
stage() {
  rm -rf "$STAGE"
  mkdir -p "$STAGE$LIB" "$STAGE/usr/bin" "$STAGE/usr/share/applications"
  local program="$STAGE$LIB/$PROGRAM"
  install -m 0755 "$TARGET_DIR/release/$PROGRAM" "$program"
  ln -s "../lib/$PROGRAM/$PROGRAM" "$STAGE/usr/bin/$PROGRAM"
  sidecars x86_64-unknown-linux-gnu "$STAGE$LIB"

  # A library that no package of the system brings goes with the app, such as an
  # ONNX Runtime that was linked from a folder.
  local name path own=()
  while read -r name _ path _; do
    [[ "$path" == /* ]] || continue
    [[ "$path" == /lib/* || "$path" == /usr/lib/* || "$path" == /lib64/* ]] && continue
    install -m 0755 "$path" "$STAGE$LIB/$name"
    own+=("$name")
  done < <(ldd "$program")
  if [[ ${#own[@]} -gt 0 ]]; then
    echo "Packing ${own[*]} with the app."
    patchelf --set-rpath "\$ORIGIN" "$program"
  fi

  # The desktop portals know an app by the name of its entry.
  cat >"$STAGE$DESKTOP_FILE" <<EOF
[Desktop Entry]
Type=Application
Name=$NAME
GenericName=Meeting Notes
Comment=$DESCRIPTION
Exec=/usr/bin/$PROGRAM %u
Icon=$ID
Terminal=false
Categories=Office;
Keywords=notes;meeting;transcription;recording;dictation;
StartupNotify=true
StartupWMClass=$ID
MimeType=x-scheme-handler/$SCHEME;
X-GNOME-UsesNotifications=true
EOF
  desktop-file-validate "$STAGE$DESKTOP_FILE"

  local size file
  while read -r size file; do
    install -Dm 0644 "$SRC_TAURI/icons/stable/$file" \
      "$STAGE/usr/share/icons/hicolor/${size}x$size/apps/$ID.png"
  done <<<"32 32x32.png
64 64x64.png
128 128x128.png
256 128x128@2x.png
512 icon.png"
  licenses "$STAGE/usr/share/doc/$PROGRAM"
}

# What the current app's packages ask for, without its web view, GTK and tray,
# and with what draws this one.
depends() {
  case "$1" in
    deb)
      jq -r --arg field "$2" '.bundle.linux.deb[$field][]
        | select(test("webkit|gtk|appindicator") | not)' "$CONFIG"
      if [[ "$2" == depends ]]; then
        printf '%s\n' libfontconfig1 libxcb1 libxkbcommon0 libxkbcommon-x11-0
      else
        echo mesa-vulkan-drivers
      fi
      ;;
    rpm)
      jq -r --arg field "$2" '.bundle.linux.rpm[$field][]
        | select(test("webkit|gtk|appindicator") | not)' "$CONFIG"
      if [[ "$2" == depends ]]; then
        printf '%s\n' fontconfig libxcb libxkbcommon libxkbcommon-x11
      else
        echo mesa-vulkan-drivers
      fi
      ;;
  esac
}

listed() {
  depends "$@" | paste -sd, - | sed 's/,/, /g'
}

deb() {
  mkdir -p "$STAGE/DEBIAN"
  cat >"$STAGE/DEBIAN/control" <<EOF
Package: $PROGRAM
Version: $PACKAGE_VERSION
Architecture: amd64
Installed-Size: $(du -sk --exclude=DEBIAN "$STAGE" | cut -f1)
Maintainer: $(jq -r .bundle.publisher "$CONFIG")
Section: utils
Priority: optional
Homepage: $HOMEPAGE
Depends: $(listed deb depends)
Recommends: $(listed deb recommends)
Description: $DESCRIPTION (preview of the native app)
 It installs beside Librelog, with its own notes and settings.
EOF
  dpkg-deb --root-owner-group -b "$STAGE" "$LINUX_FILE.deb"
  rm -rf "$STAGE/DEBIAN"
}

rpm_package() {
  local work spec
  work="$(mktemp -d)"
  spec="$work/$PROGRAM.spec"
  {
    cat <<EOF
Name: $PROGRAM
Version: $PACKAGE_VERSION
Release: 1
Summary: $DESCRIPTION (preview of the native app)
License: $LICENSE
URL: $HOMEPAGE
AutoReqProv: no
Requires: $(listed rpm depends)
Recommends: $(listed rpm recommends)
%description
It installs beside Librelog, with its own notes and settings.
%install
cp -a "$STAGE/." "%{buildroot}/"
%files
%defattr(-,root,root,-)
EOF
    # Its own folders and every file: those of the system belong to it.
    echo "%dir $LIB"
    echo "/usr/share/doc/$PROGRAM"
    (cd "$STAGE" && find . \( -type f -o -type l \) -not -path "./usr/share/doc/*" -printf '/%P\n' | sort)
  } >"$spec"
  # The files are ready, so nothing of the build machine changes them.
  rpmbuild -bb --quiet --target x86_64 \
    --define "_topdir $work/rpm" \
    --define "__os_install_post %{nil}" \
    --define "_build_id_links none" \
    --define "debug_package %{nil}" \
    --define "_binary_payload w19T0.zstdio" \
    "$spec"
  install -m 0644 "$work"/rpm/RPMS/x86_64/*.rpm "$LINUX_FILE.rpm"
  rm -rf "$work"
  sign_rpm "$LINUX_FILE.rpm"
}

sign_rpm() {
  [[ -n "${RPM_GPG_PRIVATE_KEY:-}" ]] || return 0
  local home key
  home="$(mktemp -d)"
  export GNUPGHOME="$home"
  printf '%s\n' "$RPM_GPG_PRIVATE_KEY" | gpg --batch --quiet --import
  key="$(gpg --batch --list-secret-keys --with-colons | awk -F: '$1 == "sec" { print $5; exit }')"
  [[ -n "$key" ]] || fail "RPM_GPG_PRIVATE_KEY holds no secret key"
  printf '%s' "${RPM_GPG_PASSPHRASE:-}" >"$home/passphrase"
  rpmsign --addsign \
    --define "_gpg_name $key" \
    --define "_gpg_sign_cmd_extra_args --pinentry-mode loopback --passphrase-file $home/passphrase" \
    "$1"
  gpgconf --kill all || true
  rm -rf "$home"
  unset GNUPGHOME
  echo "Signed $(basename "$1") with key $key"
}

linux() {
  stage
  deb
  rpm_package
}

# An AppImage is a runtime with the files of the app after it. Everything the
# app links is on any desktop, and what a runtime can't bring (PipeWire,
# Wayland, the graphics) has to be the computer's.
appimage() {
  local from="${1:-}"
  [[ -f "$from" ]] || fail "Give an AppImage whose runtime this one can start with"
  chmod +x "$from"
  local offset work out="$LINUX_FILE.AppImage"
  offset="$("$(realpath "$from")" --appimage-offset)"
  [[ "$offset" =~ ^[1-9][0-9]*$ ]] || fail "$from has no runtime"
  work="$(mktemp -d)"
  stage
  cp -a "$STAGE" "$work/AppDir"
  ln -s "usr/bin/$PROGRAM" "$work/AppDir/AppRun"
  cp "$STAGE$ICON" "$work/AppDir/$ID.png"
  ln -s "$ID.png" "$work/AppDir/.DirIcon"
  # Tools that install an AppImage look for its entry at the root.
  sed "s|^Exec=.*|Exec=$PROGRAM %u|" "$STAGE$DESKTOP_FILE" >"$work/AppDir/$ID.desktop"
  cp "$work/AppDir/$ID.desktop" "$work/AppDir$DESKTOP_FILE"
  mksquashfs "$work/AppDir" "$work/files" -root-owned -noappend -comp zstd -quiet -no-progress
  head -c "$offset" "$from" >"$out"
  cat "$work/files" >>"$out"
  chmod 0755 "$out"
  rm -rf "$work"
  sign_for_updates "$out"
}

macos() {
  local contents="$MACOS_APP/Contents" identity="${APPLE_SIGNING_IDENTITY:--}"
  rm -rf "$BUNDLE_DIR/macos"
  mkdir -p "$contents/MacOS" "$contents/Resources/mlx-swift_Cmlx.bundle"
  install -m 0755 "$TARGET_DIR/release/$PROGRAM" "$contents/MacOS/$PROGRAM"
  sidecars aarch64-apple-darwin "$contents/MacOS"
  install -m 0644 "$SRC_TAURI/resources/graphite/AppIcon.icns" "$contents/Resources/AppIcon.icns"
  # crates/transcribe-soniqo's build leaves it there.
  install -m 0644 "$SRC_TAURI/resources/mlx.metallib" \
    "$contents/Resources/mlx-swift_Cmlx.bundle/default.metallib"
  licenses "$contents/Resources/licenses"

  # The texts that ask for the microphone and the rest are the current app's.
  local plist="$contents/Info.plist" key value
  cp "$SRC_TAURI/Info.plist" "$plist"
  plutil -remove CFBundleIconName "$plist"
  while IFS='=' read -r key value; do
    plutil -replace "$key" -string "$value" "$plist"
  done <<EOF
CFBundleDevelopmentRegion=en
CFBundleDisplayName=$NAME
CFBundleExecutable=$PROGRAM
CFBundleIdentifier=$ID
CFBundleInfoDictionaryVersion=6.0
CFBundleName=$NAME
CFBundlePackageType=APPL
CFBundleShortVersionString=$VERSION
CFBundleVersion=${BUNDLE_VERSION:-1}
LSApplicationCategoryType=public.app-category.productivity
LSMinimumSystemVersion=$(jq -r .bundle.macOS.minimumSystemVersion "$CONFIG")
EOF
  plutil -replace NSHighResolutionCapable -bool true "$plist"
  plutil -replace CFBundleURLTypes -json \
    "[{\"CFBundleURLName\":\"$ID\",\"CFBundleURLSchemes\":[\"$SCHEME\"]}]" "$plist"
  plutil -lint "$plist"

  # What is inside is signed first.
  local sidecar
  for sidecar in "$contents/MacOS/$SERVER" "$contents/MacOS/$CLI"; do
    if [[ -f "$sidecar" ]]; then
      codesign --force --options runtime --sign "$identity" "$sidecar"
    fi
  done
  codesign --force --options runtime --sign "$identity" \
    --entitlements "$SRC_TAURI/Entitlements.plist" "$MACOS_APP"

  COPYFILE_DISABLE=1 tar -czf "$MACOS_FILE.app.tar.gz" -C "$BUNDLE_DIR/macos" "$NAME.app"
  sign_for_updates "$MACOS_FILE.app.tar.gz"

  local disk="$BUNDLE_DIR/macos/disk"
  mkdir "$disk"
  cp -R "$MACOS_APP" "$disk/"
  ln -s /Applications "$disk/Applications"
  hdiutil create -quiet -ov -volname "$NAME" -srcfolder "$disk" -format UDZO "$MACOS_FILE.dmg"
  rm -rf "$disk"
}

updates_verify() {
  if [[ "${REQUIRE_SIGNATURE:-}" == 1 ]]; then
    node "$ROOT/scripts/release.mjs" verify-updater-signature "$1" "$1.sig" "$CONFIG"
  fi
}

expect() {
  local what="$1" lines="$2" expected
  shift 2
  for expected in "$@"; do
    grep -Fxq -- "$expected" <<<"$lines" || fail "$what lacks $expected"
  done
}

verify() {
  if [[ "$(uname -s)" == Darwin ]]; then
    codesign --verify --deep --strict --verbose=2 "$MACOS_APP"
    [[ "$(plutil -extract CFBundleIdentifier raw "$MACOS_APP/Contents/Info.plist")" == "$ID" ]] ||
      fail "$MACOS_APP is not $ID"
    local sidecar
    for sidecar in "$SERVER" "$CLI"; do
      [[ -f "$MACOS_APP/Contents/MacOS/$sidecar" || "${WITHOUT_SIDECARS:-}" == 1 ]] ||
        fail "$MACOS_APP lacks $sidecar"
    done
    updates_verify "$MACOS_FILE.app.tar.gz"
    return
  fi

  local expected=("$LIB/$PROGRAM" "/usr/bin/$PROGRAM" "$DESKTOP_FILE" "$ICON" "/usr/share/doc/$PROGRAM/LICENSE")
  if [[ "${WITHOUT_SIDECARS:-}" != 1 ]]; then
    expected+=("$LIB/$SERVER" "$LIB/$CLI")
  fi
  local files deb="$LINUX_FILE.deb" rpm="$LINUX_FILE.rpm"
  [[ "$(dpkg-deb --field "$deb" Package)" == "$PROGRAM" ]] || fail "$deb is not $PROGRAM"
  [[ "$(dpkg-deb --field "$deb" Version)" == "$PACKAGE_VERSION" ]] ||
    fail "$deb is not at version $PACKAGE_VERSION"
  files="$(dpkg-deb --fsys-tarfile "$deb" | tar -t | sed 's|^\./|/|')"
  expect "$deb" "$files" "${expected[@]}"
  # It must install beside the current app.
  if grep -Eq '^/usr/bin/librelog(-cli|-llama-server|-chrome-native-host)?$' <<<"$files"; then
    fail "$deb has files of the current app"
  fi

  [[ "$(rpm -qp --qf '%{NAME} %{VERSION} %{ARCH}' "$rpm")" == "$PROGRAM $PACKAGE_VERSION x86_64" ]] ||
    fail "$rpm is not $PROGRAM $PACKAGE_VERSION for x86_64"
  expect "$rpm" "$(rpm -qpl "$rpm")" "${expected[@]}"
  local requires
  mapfile -t requires < <(depends rpm depends)
  expect "$rpm" "$(rpm -qpR "$rpm")" "${requires[@]}"

  local image="$LINUX_FILE.AppImage"
  if [[ -f "$image" ]]; then
    local offset
    offset="$("$image" --appimage-offset)"
    [[ "$offset" =~ ^[1-9][0-9]*$ ]] || fail "$image does not start"
    files="$(unsquashfs -o "$offset" -l -d "" "$image")"
    expect "$image" "$files" "${expected[@]}" /AppRun "/$ID.desktop" "/$ID.png"
    updates_verify "$image"
  elif [[ "${REQUIRE_SIGNATURE:-}" == 1 ]]; then
    fail "$image is missing"
  fi
}

# An app still running at the timeout passes, as one that ends on its own does
# not. It gets a home of its own and no network, where it would look for updates.
smoke() {
  local work status=0 nowhere=http://127.0.0.1:9
  work="$(mktemp -d)"
  dpkg-deb -x "$LINUX_FILE.deb" "$work/files"
  mkdir -p "$work/home" "$work/run"
  chmod 0700 "$work/run"
  local missing
  missing="$(env -u LD_LIBRARY_PATH ldd "$work/files$LIB/$PROGRAM" | grep "not found" || true)"
  [[ -z "$missing" ]] || fail "The app links libraries the system lacks: $missing"
  env -u LD_LIBRARY_PATH -u WAYLAND_DISPLAY HOME="$work/home" XDG_RUNTIME_DIR="$work/run" \
    XDG_CONFIG_HOME="$work/home/.config" XDG_DATA_HOME="$work/home/.local/share" \
    XDG_CACHE_HOME="$work/home/.cache" \
    HTTP_PROXY="$nowhere" HTTPS_PROXY="$nowhere" ALL_PROXY="$nowhere" NO_PROXY="" \
    http_proxy="$nowhere" https_proxy="$nowhere" all_proxy="$nowhere" no_proxy="" \
    timeout --signal=TERM 30s xvfb-run -a dbus-run-session -- \
    "$work/files$LIB/$PROGRAM" >"$work/log" 2>&1 || status=$?
  cat "$work/log"
  [[ -f "$work/home/.local/share/$ID/app.db" ]] || fail "The app opened no notes of its own"
  rm -rf "$work"
  [[ $status -eq 124 ]] || fail "The app ended before the timeout with status $status"
}

assets() {
  local file files
  if [[ "$(uname -s)" == Darwin ]]; then
    files=("$MACOS_FILE.dmg" "$MACOS_FILE.app.tar.gz" "$MACOS_FILE.app.tar.gz.sig")
  else
    files=("$LINUX_FILE.AppImage" "$LINUX_FILE.AppImage.sig" "$LINUX_FILE.deb" "$LINUX_FILE.rpm")
  fi
  for file in "${files[@]}"; do
    [[ -f "$file" ]] || fail "$file is missing"
    echo "$file"
  done
}

case "${1:-}" in
  build | linux | macos | verify | smoke | assets) "$1" ;;
  appimage) appimage "${2:-}" ;;
  *)
    echo "Usage: $0 build | linux | appimage <AppImage> | macos | verify | smoke | assets" >&2
    exit 1
    ;;
esac
