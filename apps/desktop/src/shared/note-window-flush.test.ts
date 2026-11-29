import { afterEach, beforeEach, expect, test, vi } from "vitest";

type Handler = (event: { payload: never }) => unknown;

// One event bus shared by the main window and the note windows.
const bus = vi.hoisted(() => ({
  handlers: new Map<string, Set<Handler>>(),
  windows: [] as string[],
  current: "main",
}));

vi.mock("@tauri-apps/api/event", () => {
  const deliver = async (event: string, payload: unknown) => {
    for (const handler of bus.handlers.get(event) ?? []) {
      void handler({ payload: payload as never });
    }
  };
  return {
    listen: async (event: string, handler: Handler) => {
      const handlers = bus.handlers.get(event) ?? new Set();
      handlers.add(handler);
      bus.handlers.set(event, handlers);
      return () => handlers.delete(handler);
    },
    emit: deliver,
    emitTo: (_target: string, event: string, payload: unknown) =>
      deliver(event, payload),
  };
});

vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getAllWebviewWindows: async () => bus.windows.map((label) => ({ label })),
  getCurrentWebviewWindow: () => ({ label: bus.current }),
}));

import {
  flushNoteWindowsWithin,
  saveNoteWindowOnAppExit,
} from "./note-window-flush";

beforeEach(() => {
  vi.useFakeTimers();
  bus.handlers.clear();
  bus.windows = ["main", "note-a", "note-b"];
});

afterEach(() => {
  vi.useRealTimers();
});

async function openNoteWindow(label: string, save: () => Promise<void>) {
  bus.current = label;
  await saveNoteWindowOnAppExit(save);
  bus.current = "main";
}

test("quitting waits for every open note window to save, but never past the timeout", async () => {
  const saved: string[] = [];
  let finishB = () => {};
  await openNoteWindow("note-a", async () => {
    saved.push("note-a");
  });
  await openNoteWindow(
    "note-b",
    () =>
      new Promise<void>((resolve) => {
        finishB = () => {
          saved.push("note-b");
          resolve();
        };
      }),
  );

  let done = false;
  const flushing = flushNoteWindowsWithin(2000).then(() => (done = true));
  await vi.advanceTimersByTimeAsync(500);
  expect(saved).toEqual(["note-a"]);
  expect(done).toBe(false);
  finishB();
  await flushing;
  expect(saved).toEqual(["note-a", "note-b"]);

  bus.windows = ["main", "note-a", "note-c"];
  done = false;
  const stuck = flushNoteWindowsWithin(2000).then(() => (done = true));
  await vi.advanceTimersByTimeAsync(1999);
  expect(done).toBe(false);
  await vi.advanceTimersByTimeAsync(1);
  await stuck;
  expect(done).toBe(true);
});
