import { emitTo, listen } from "@tauri-apps/api/event";

import { commands as dictation } from "@anlg/plugin-dictation";
import { commands as windows } from "@anlg/plugin-windows";

// The dictation picker's window and what it says back to the main window.
export const PICKER_WINDOW = "dictation-picker";
export const PICKER_OPENED = "dictation-picker:opened";
export const PICKER_CHOSEN = "dictation-picker:chosen";
export const PICKER_CLOSED = "dictation-picker:closed";

// The picker's window is gone before its text goes in, so the app it was
// opened over has the focus again, or is brought back.
const FOCUS_SETTLE_MS = 100;

let open = false;

export function isPickerOpen() {
  return open;
}

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/**
 * Opens the picker over the app in front, and pastes the dictation chosen in
 * it into that app. Resolves once the picker closes; rejects when the chosen
 * text could not go in.
 */
export async function pickAndPaste(): Promise<void> {
  if (open) return;
  open = true;
  const stops: (() => void)[] = [];
  try {
    const target = await dictation.dictationReturnTarget();
    let settle: (text: string | null) => void = () => {};
    const outcome = new Promise<string | null>((resolve) => {
      settle = resolve;
    });
    stops.push(
      await listen<{ text: string }>(PICKER_CHOSEN, ({ payload }) =>
        settle(payload.text),
      ),
      await listen(PICKER_CLOSED, () => settle(null)),
    );
    unwrap(await windows.windowShow({ type: "dictationPicker" }));
    await emitTo(PICKER_WINDOW, PICKER_OPENED);
    const text = await outcome;
    unwrap(await windows.windowHide({ type: "dictationPicker" }));
    if (!text) return;
    await new Promise((resolve) => setTimeout(resolve, FOCUS_SETTLE_MS));
    unwrap(
      target
        ? await dictation.insertTextInto(text, target)
        : await dictation.insertText(text),
    );
  } finally {
    stops.forEach((stop) => stop());
    open = false;
  }
}
