import { WebviewWindow } from "@tauri-apps/api/webviewWindow";

import { commands as windows } from "@anlg/plugin-windows";

/** Brings the scratchpad up over the app in front, or puts it away when it is already there. */
export async function toggleScratchpad(): Promise<void> {
  const open = await WebviewWindow.getByLabel("scratchpad");
  if (open && (await open.isVisible()) && (await open.isFocused())) {
    const hidden = await windows.windowHide({ type: "scratchpad" });
    if (hidden.status === "error") throw new Error(hidden.error);
    return;
  }
  const shown = await windows.windowShow({ type: "scratchpad" });
  if (shown.status === "error") throw new Error(shown.error);
}
