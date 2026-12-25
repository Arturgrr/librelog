#!/usr/bin/env bash
# Usage: bash scripts/linux-window-relaunch.sh /path/to/librelog
# Requires Xvfb, Openbox, xdotool, xprop and dbus-run-session.
. "$(dirname "$0")/bash-guard.sh"
set -euo pipefail

profile="$(mktemp -d)"
trap 'rm -rf "$profile"' EXIT
export HOME="$profile" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data"
export XDG_CACHE_HOME="$profile/cache" GDK_BACKEND=x11 XDG_SESSION_TYPE=x11
export XDG_RUNTIME_DIR="$profile/runtime"
mkdir -m 700 "$XDG_RUNTIME_DIR"
unset WAYLAND_DISPLAY

xvfb-run -a dbus-run-session -- bash -eu -s -- "${1:?expected the desktop binary}" <<'SESSION'
openbox &
wm=$!
trap 'kill "$wm" 2>/dev/null || true' EXIT
timeout 10 bash -c 'until xprop -root _NET_SUPPORTING_WM_CHECK | grep -q 0x; do sleep 0.1; done'
"$1" &
app=$!
trap 'kill "$app" "$wm" 2>/dev/null || true' EXIT

window="$(timeout 30 xdotool search --sync --onlyvisible --limit 1 --pid "$app")"
# Allow the first launch to finish requesting focus before minimizing.
sleep 4
xdotool windowminimize "$window"
timeout 5 bash -c 'until xprop -id "$1" _NET_WM_STATE | grep -q _NET_WM_STATE_HIDDEN; do sleep 0.1; done' _ "$window"
echo "Minimized $window, launching again"
timeout 15 "$1"
# A second launch must bring back the same window without taskbar interaction.
restored="$(timeout 10 xdotool search --sync --onlyvisible --limit 1 --pid "$app")"
[[ "$restored" == "$window" ]]
if xprop -id "$window" _NET_WM_STATE | grep -q _NET_WM_STATE_HIDDEN; then
  exit 1
fi
SESSION
