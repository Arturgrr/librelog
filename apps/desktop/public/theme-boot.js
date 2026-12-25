(function () {
  // Fast path before React boots. `main.tsx` re-reads settings.json and syncs this key.
  var stored = localStorage.getItem("librelog-theme");
  // A new install opens dark, whatever the system uses.
  var theme =
    stored === null
      ? "dark"
      : stored === "light" || stored === "dark" || stored === "system"
        ? stored
        : "system";
  var prefersDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
  var isDark =
    theme === "dark" ? true : theme === "light" ? false : prefersDark;
  document.documentElement.classList.toggle("dark", isDark);

  var internals = window.__TAURI_INTERNALS__;
  var label =
    internals &&
    internals.metadata &&
    internals.metadata.currentWindow &&
    internals.metadata.currentWindow.label;

  // Annotate's overlay and capsule on Linux: transparent from the first
  // paint, never the app's loading screen (`main.tsx` renders them bare).
  if (label === "annotate-ink" || label === "annotate-capsule") {
    document.documentElement.dataset.overlayWindow = "";
  }

  var ua = navigator.userAgent;
  var isLinuxDesktop = /\bLinux\b/.test(ua) && !/Android/.test(ua);
  // WebKitGTK draws on the CPU here (startup.rs turns its DMA-BUF renderer
  // off), where masks over scrolling content cost a quarter of the frames.
  if (isLinuxDesktop) {
    document.documentElement.dataset.softwareRendered = "";
  }

  // The undecorated Linux main window has a border of its own;
  // `useRoundedWindowFrame` takes over `data-rounded-window` once React mounts.
  // It stays opaque and square: without accelerated compositing, a transparent
  // WebKitGTK window loses everything outside the area it repaints.
  if (isLinuxDesktop && label === "main") {
    document.documentElement.dataset.roundedWindow = "";
    var windowState = function (command) {
      return internals
        .invoke("plugin:window|" + command, { label: label })
        .catch(function () {
          return false;
        });
    };
    Promise.all([windowState("is_maximized"), windowState("is_fullscreen")])
      .then(function (states) {
        if (
          (states[0] || states[1]) &&
          !document.documentElement.hasAttribute("data-rounded-window-owner")
        ) {
          delete document.documentElement.dataset.roundedWindow;
        }
      })
      .catch(function () {});
  }
})();
