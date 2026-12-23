# chrome-native-host

Native messaging host for Librelog's browser extension (`browser-extension/`), for Chromium browsers and Firefox. The browser starts it for each connection; it passes messages to the running app and keeps no state. The app's side is `plugins/local-api/src/browser_meeting`, and `apps/desktop/src/stt/browser-meeting` decides what each message does.

```
Meet tab (activeTab, after a click on the toolbar button)
  │ runtime.connectNative("com.arturgrr.librelog.browser_meeting")
  ▼
this host ── stdin/stdout, u32 native-endian length + JSON
  │ hello { secret, origin } to 127.0.0.1:<port>
  ▼
plugins/local-api browser_meeting ── Tauri events ── main window
```

## Rules

- The app writes `{dirs::data_dir()}/librelog-browser-meeting/<identifier>.json` (0600) with its port and two secrets that last one run. Skip a record other users can read. Send `secret` first; go on only when the app answers with `answer`.
- Pass on only the `meeting_*` messages in `FORWARDED`. When the browser closes stdin, shut down the write half; the app then lets go of the tab.
- Keep it small and synchronous. The library half is shared with the app; it must not depend on app crates.
- The ids in `CHROME_ORIGIN` and `FIREFOX_ID` belong to the manifests in `browser-extension/manifests`. Changing one side alone breaks the bridge.
