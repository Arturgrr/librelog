#!/bin/bash
rustc="$1"; shift
prev=""; crate=""
for a in "$@"; do [[ "$prev" == --crate-name ]] && crate="$a"; prev="$a"; done
case "$crate" in
  anarlog_desktop_lib | librelog | desktop | tauri_plugin_dictation | tauri_plugin_transcription)
    RUSTC_BOOTSTRAP=1 exec "$rustc" "$@" -Ztime-passes ;;
esac
exec "$rustc" "$@"
