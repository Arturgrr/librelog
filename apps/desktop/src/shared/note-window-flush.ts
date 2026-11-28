import { emit, emitTo, listen } from "@tauri-apps/api/event";
import {
  getAllWebviewWindows,
  getCurrentWebviewWindow,
} from "@tauri-apps/api/webviewWindow";

// Each note window has its own editors and write queue, which the main
// window's exit flush cannot reach.
const FLUSH_REQUESTED_EVENT = "note-window-flush-requested";
const FLUSHED_EVENT = "note-window-flushed";

/**
 * Asks every open note window to save its edits and waits until each says it
 * has, at most `timeoutMs`.
 */
export async function flushNoteWindowsWithin(timeoutMs: number) {
  const waiting = new Set(
    (await getAllWebviewWindows())
      .map((window) => window.label)
      .filter((label) => label.startsWith("note-")),
  );
  if (waiting.size === 0) return;

  const id = crypto.randomUUID();
  let flushed = () => {};
  const allFlushed = new Promise<void>((resolve) => (flushed = resolve));
  const unlisten = await listen<{ id: string; label: string }>(
    FLUSHED_EVENT,
    ({ payload }) => {
      if (payload.id !== id) return;
      waiting.delete(payload.label);
      if (waiting.size === 0) flushed();
    },
  );
  let timeout: ReturnType<typeof setTimeout> | undefined;
  try {
    await emit(FLUSH_REQUESTED_EVENT, { id });
    await Promise.race([
      allFlushed,
      new Promise<void>(
        (resolve) => (timeout = setTimeout(resolve, timeoutMs)),
      ),
    ]);
  } finally {
    clearTimeout(timeout);
    unlisten();
  }
}

/** In a note window: runs `save` when the app quits, then tells the main window. */
export function saveNoteWindowOnAppExit(save: () => Promise<void>) {
  const { label } = getCurrentWebviewWindow();
  return listen<{ id: string }>(FLUSH_REQUESTED_EVENT, async ({ payload }) => {
    await save();
    await emitTo("main", FLUSHED_EVENT, { id: payload.id, label });
  });
}
