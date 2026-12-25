#!/usr/bin/env bash
# Builds, checks and smoke-tests the stable app's Windows installer (NSIS,
# x86_64), from Git Bash on Windows. release.yaml and desktop_ci.yaml's
# windows_bundle job run the same steps:
#
#   windows-installer.sh build   cargo xtask prepare-binaries, then tauri build
#   windows-installer.sh verify  the installer's name and its signatures
#   windows-installer.sh smoke   installs it silently, starts the app and the
#                                command-line tool, then uninstalls it
#   windows-installer.sh assets  prints the files a release uploads
#
# There is no MSI: Windows Installer takes no version such as 0.1.0-beta.1.
#
# Without TAURI_SIGNING_PRIVATE_KEY the build has no updater signature; with
# REQUIRE_SIGNATURE=1, verify fails unless that signature matches the public
# key in tauri.conf.json.
#
# With WINDOWS_CERTIFICATE (a code signing certificate and its key, a base64
# .pfx, its password in WINDOWS_CERTIFICATE_PASSWORD) build signs the app, the
# programs beside it and the installer, and verify checks the installer's
# signature. Without it they ship unsigned and SmartScreen warns about them.

. "$(dirname "$0")/bash-guard.sh"

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET=x86_64-pc-windows-msvc
SRC_TAURI="$ROOT/apps/desktop/src-tauri"
VERSION="$(node -p 'require(process.argv[1]).version' "$(cygpath -m "$ROOT/apps/desktop/package.json")")"
STABLE_CONFIG="$SRC_TAURI/tauri.conf.stable.json"
if [[ -n "${CARGO_TARGET_DIR:-}" ]]; then
  TARGET_DIR="$(cygpath -u "$CARGO_TARGET_DIR")"
else
  # Where apps/desktop/src-tauri/.cargo/config.toml puts the build.
  TARGET_DIR="$SRC_TAURI/target"
fi
# No --target: the triple would make transcribe.cpp's CMake paths longer than
# MSBuild takes.
BUNDLE_DIR="$TARGET_DIR/release/bundle/nsis"
INSTALLER="$BUNDLE_DIR/Librelog_${VERSION}_x64-setup.exe"
PROGRAMS=(librelog librelog-cli librelog-chrome-native-host librelog-llama-server)

fail() {
  echo "::error::$*" >&2
  exit 1
}

# Imports WINDOWS_CERTIFICATE and prints its thumbprint.
import_certificate() {
  local pfx
  pfx="$(mktemp --suffix=.pfx)"
  base64 --decode <<<"$WINDOWS_CERTIFICATE" >"$pfx"
  # The password stays in the environment, out of the command line.
  PFX="$(cygpath -w "$pfx")" powershell.exe -NoProfile -NonInteractive -Command '
    $ErrorActionPreference = "Stop"
    $password = if ($env:WINDOWS_CERTIFICATE_PASSWORD) {
      ConvertTo-SecureString $env:WINDOWS_CERTIFICATE_PASSWORD -AsPlainText -Force
    } else { New-Object System.Security.SecureString }
    $certificate = Import-PfxCertificate -FilePath $env:PFX -CertStoreLocation Cert:\CurrentUser\My -Password $password |
      Where-Object HasPrivateKey | Select-Object -First 1
    if (-not $certificate) { throw "WINDOWS_CERTIFICATE holds no private key" }
    $certificate.Thumbprint
  ' | tr -d '\r\n' || { rm -f "$pfx"; return 1; }
  rm -f "$pfx"
}

build() {
  export APP_VERSION="${APP_VERSION:-$VERSION}"
  TAURI_ENV_TARGET_TRIPLE="$TARGET" cargo xtask prepare-binaries

  local thumbprint="" updater_artifacts=true
  [[ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]] || updater_artifacts=false
  if [[ -n "${WINDOWS_CERTIFICATE:-}" ]]; then
    thumbprint="$(import_certificate)"
    [[ -n "$thumbprint" ]] || fail "WINDOWS_CERTIFICATE could not be imported"
  fi

  jq --argjson updater "$updater_artifacts" --arg thumbprint "$thumbprint" '
    .bundle.externalBin = ((.bundle.externalBin // []) + $ARGS.positional | unique)
    | if $updater then . else .bundle.createUpdaterArtifacts = false end
    | if $thumbprint == "" then . else
        .bundle.windows.certificateThumbprint = $thumbprint
        | .bundle.windows.digestAlgorithm = "sha256"
        | .bundle.windows.timestampUrl = "http://timestamp.digicert.com"
      end
  ' --args binaries/librelog-chrome-native-host binaries/librelog-llama-server \
    resources/cli/librelog-cli <"$STABLE_CONFIG" >"$STABLE_CONFIG.tmp"
  mv "$STABLE_CONFIG.tmp" "$STABLE_CONFIG"

  (
    cd "$ROOT/apps/desktop"
    pnpm tauri build --ci --bundles nsis --config src-tauri/tauri.conf.stable.json
  )
}

verify() {
  [[ -f "$INSTALLER" ]] || fail "$INSTALLER was not built"
  if [[ "${REQUIRE_SIGNATURE:-}" == 1 ]]; then
    node "$(cygpath -m "$ROOT/scripts/release.mjs")" verify-updater-signature \
      "$(cygpath -m "$INSTALLER")" "$(cygpath -m "$INSTALLER.sig")" \
      "$(cygpath -m "$SRC_TAURI/tauri.conf.json")"
  fi
  if [[ -n "${WINDOWS_CERTIFICATE:-}" ]]; then
    local status
    status="$(FILE="$(cygpath -w "$INSTALLER")" powershell.exe -NoProfile -NonInteractive \
      -Command '(Get-AuthenticodeSignature $env:FILE).Status' | tr -d '\r\n')"
    [[ "$status" == Valid ]] || fail "The installer's signature is $status"
  fi
}

# Whether librelog.exe runs from the folder in APP.
app_runs() {
  APP="$1" powershell.exe -NoProfile -NonInteractive -Command '
    $running = Get-Process librelog -ErrorAction SilentlyContinue |
      Where-Object { $_.Path -eq (Join-Path $env:APP "librelog.exe") }
    if (-not $running) { exit 1 }
  '
}

smoke() {
  local folder windows_folder program
  folder="$(cygpath -u "${RUNNER_TEMP:-$TEMP}")/librelog-smoke"
  windows_folder="$(cygpath -w "$folder")"
  # Git Bash would turn /S and /D= into paths.
  export MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*'

  "$INSTALLER" /S "/D=$windows_folder"
  for program in "${PROGRAMS[@]}"; do
    [[ -f "$folder/$program.exe" ]] || fail "The installer left out $program.exe"
  done
  "$folder/librelog-cli.exe" --help >/dev/null

  # An app still running after half a minute passes, as one that crashes or
  # exits on startup does not.
  "$folder/librelog.exe" &
  sleep 30
  app_runs "$windows_folder" || fail "Librelog exited during the smoke test"
  kill %1 2>/dev/null || true
  APP="$windows_folder" powershell.exe -NoProfile -NonInteractive -Command '
    Get-Process | Where-Object { $_.Path -like (Join-Path $env:APP "*") } | Stop-Process -Force
  '
  sleep 2

  # The uninstaller carries on in a copy of itself unless _?= names its folder.
  "$folder/uninstall.exe" /S "_?=$windows_folder"
  [[ ! -f "$folder/librelog.exe" ]] || fail "The uninstaller left librelog.exe"
}

assets() {
  # The signature first: an installer without one never reaches a release.
  echo "$INSTALLER.sig"
  echo "$INSTALLER"
}

case "${1:-}" in
  build) build ;;
  verify) verify ;;
  smoke) smoke ;;
  assets) assets ;;
  *)
    echo "Usage: $0 build | verify | smoke | assets" >&2
    exit 1
    ;;
esac
