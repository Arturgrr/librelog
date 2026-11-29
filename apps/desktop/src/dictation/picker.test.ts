import { afterEach, expect, test, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
  windowShow: vi.fn(async () => ({ status: "ok", data: null })),
  windowHide: vi.fn(async () => ({ status: "ok", data: null })),
  insertText: vi.fn(async () => ({ status: "ok", data: null })),
  insertTextInto: vi.fn(async () => ({ status: "ok", data: null })),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (
    name: string,
    listener: (event: { payload: unknown }) => void,
  ) => {
    mocks.listeners.set(name, listener);
    return () => mocks.listeners.delete(name);
  },
  emitTo: async () => {},
}));
vi.mock("@anlg/plugin-windows", () => ({
  commands: { windowShow: mocks.windowShow, windowHide: mocks.windowHide },
}));
vi.mock("@anlg/plugin-dictation", () => ({
  commands: {
    dictationReturnTarget: async () => ({ pid: 42, window: null }),
    insertText: mocks.insertText,
    insertTextInto: mocks.insertTextInto,
  },
}));

import { PICKER_CHOSEN, PICKER_CLOSED, pickAndPaste } from "./picker";

afterEach(() => vi.clearAllMocks());

test("the dictation chosen in the picker goes into the app it was opened over, and a closed picker pastes nothing", async () => {
  const chosen = pickAndPaste();
  await vi.waitFor(() => expect(mocks.windowShow).toHaveBeenCalled());
  mocks.listeners.get(PICKER_CHOSEN)?.({ payload: { text: "An older one" } });
  await chosen;
  expect(mocks.windowHide).toHaveBeenCalled();
  expect(mocks.insertTextInto).toHaveBeenCalledWith("An older one", {
    pid: 42,
    window: null,
  });

  const closed = pickAndPaste();
  await vi.waitFor(() => expect(mocks.windowShow).toHaveBeenCalledTimes(2));
  mocks.listeners.get(PICKER_CLOSED)?.({ payload: null });
  await closed;
  expect(mocks.insertTextInto).toHaveBeenCalledTimes(1);
  expect(mocks.insertText).not.toHaveBeenCalled();
});
