import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  settings: {} as Record<string, unknown>,
  validate: vi.fn(),
  save: vi.fn(),
  cleanup: vi.fn(),
}));
vi.mock("@anlg/plugin-shortcut", () => ({
  commands: { validate: mocks.validate },
}));
vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => "macos" }));
vi.mock("~/settings/queries", () => {
  const stored = () => ({
    values: mocks.settings,
    hasValues: new Set(Object.keys(mocks.settings)),
  });
  return {
    getStoredSettingValues: async () => stored(),
    useStoredSettingValues: stored,
    setSettingValues: mocks.save,
  };
});
vi.mock("~/dictation/lifecycle", () => ({
  waitForDictationCleanup: mocks.cleanup,
}));
vi.mock("./status", () => ({ useRegistrationError: () => null }));
vi.mock("./desktop", () => ({ DesktopShortcutsNote: () => null }));

import type { ShortcutKey } from "./registry";
import { ShortcutRow } from "./row";

import { useDictationStatus } from "~/dictation/state";

function setup(
  shortcuts = ["Control+Alt+Space"],
  shortcut: ShortcutKey = "dictation_shortcuts",
) {
  mocks.settings = {
    dictation_shortcuts: JSON.stringify(shortcuts),
    dictation_shortcut_modes: JSON.stringify(shortcuts.map(() => "hold")),
    dictation_enabled: true,
    ...mocks.settings,
  };
  return render(
    <QueryClientProvider
      client={
        new QueryClient({ defaultOptions: { mutations: { retry: false } } })
      }
    >
      <ShortcutRow shortcut={shortcut} />
    </QueryClientProvider>,
  );
}

async function start(name: string | RegExp = /^Change shortcut/) {
  fireEvent.click(screen.getByRole("button", { name }));
  await screen.findByText("Press the shortcut…");
}

// Keys go to the page, not to the clicked button: WebKit does not focus a
// button on click.
function press(init: KeyboardEventInit) {
  fireEvent.keyDown(document.body, init);
  fireEvent.keyUp(document.body, { ...init, ctrlKey: false, altKey: false });
}

// Builds before shortcut modes keep reading the first shortcut and the
// Hands-free switch.
function saved(shortcuts: string[]) {
  return {
    dictation_shortcuts: JSON.stringify(shortcuts),
    dictation_shortcut: shortcuts[0],
    dictation_shortcut_modes: JSON.stringify(shortcuts.map(() => "hold")),
    dictation_hands_free: false,
    shortcut_bindings: "{}",
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.settings = {};
  mocks.validate.mockResolvedValue({ status: "ok", data: null });
  mocks.save.mockResolvedValue(undefined);
  mocks.cleanup.mockResolvedValue(undefined);
  useDictationStatus.setState({ capturingShortcut: false });
});
afterEach(cleanup);

describe("shortcut row", () => {
  it("captures keys pressed anywhere on the page and saves them at once", async () => {
    setup();
    await start();
    expect(useDictationStatus.getState().capturingShortcut).toBe(true);
    press({ key: "d", code: "KeyD", ctrlKey: true, altKey: true });
    await waitFor(() =>
      expect(mocks.save).toHaveBeenCalledWith(saved(["Control+Alt+KeyD"])),
    );
    await waitFor(() =>
      expect(useDictationStatus.getState().capturingShortcut).toBe(false),
    );
  });

  it("adds a double tap of the left Option key as a second shortcut", async () => {
    setup();
    await start("Add another shortcut");
    const option = { key: "Alt", code: "AltLeft", altKey: true };
    press(option);
    press(option);
    await waitFor(() =>
      expect(mocks.save).toHaveBeenCalledWith(
        saved(["Control+Alt+Space", "DoubleTap+AltLeft"]),
      ),
    );
    expect(mocks.save).toHaveBeenCalledTimes(1);
  });

  it("takes only modifiers for drawing on a recording", async () => {
    setup([], "capture_draw_shortcut");
    await start();
    press({ key: "d", code: "KeyD", ctrlKey: true });
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(mocks.save).not.toHaveBeenCalled();
    press({ key: "Control", code: "ControlRight" });
    await waitFor(() =>
      expect(mocks.save).toHaveBeenCalledWith({
        capture_draw_shortcut: "ControlRight",
        shortcut_bindings: "{}",
      }),
    );
  });

  it("records modifiers let go with nothing else as a chord with their sides", async () => {
    setup();
    await start("Add another shortcut");
    const left = { key: "Alt", code: "AltLeft", altKey: true };
    const right = { key: "Alt", code: "AltRight", altKey: true };
    fireEvent.keyDown(document.body, left);
    fireEvent.keyDown(document.body, right);
    fireEvent.keyUp(document.body, { ...left, altKey: true });
    fireEvent.keyUp(document.body, { ...right, altKey: false });
    await waitFor(() =>
      expect(mocks.save).toHaveBeenCalledWith(
        saved(["Control+Alt+Space", "AltLeft+AltRight"]),
      ),
    );
  });

  it("records a side mouse button with its modifiers but never a left click", async () => {
    setup();
    await start("Add another shortcut");
    fireEvent.pointerDown(screen.getByRole("textbox"), { button: 0 });
    fireEvent.pointerDown(document.body, { button: 3, shiftKey: true });
    await waitFor(() =>
      expect(mocks.save).toHaveBeenCalledWith(
        saved(["Control+Alt+Space", "Shift+Mouse4"]),
      ),
    );
  });

  it.each(["Escape", "click outside", "unmount"])(
    "cancels on %s without saving",
    async (action) => {
      const view = setup();
      await start();
      if (action === "unmount") view.unmount();
      else if (action === "click outside") fireEvent.pointerDown(document.body);
      else press({ key: "Escape", code: "Escape" });
      expect(useDictationStatus.getState().capturingShortcut).toBe(false);
      expect(screen.queryByRole("textbox")).toBeNull();
      press({ key: "d", code: "KeyD", ctrlKey: true });
      expect(mocks.validate).not.toHaveBeenCalled();
    },
  );

  it("rejects a shortcut already in the list in another modifier order", async () => {
    setup(["Alt+Control+Space"]);
    await start("Add another shortcut");
    press({ key: " ", code: "Space", ctrlKey: true, altKey: true });
    expect((await screen.findByRole("alert")).textContent).toBe(
      "This shortcut is already in your list.",
    );
    expect(mocks.validate).not.toHaveBeenCalled();
    expect(useDictationStatus.getState().capturingShortcut).toBe(true);
  });

  it("keeps capturing with the error shown when validation fails", async () => {
    mocks.validate.mockResolvedValue({
      status: "error",
      error: "Choose a modifier.",
    });
    setup();
    await start();
    press({ key: "d", code: "KeyD" });
    expect((await screen.findByRole("alert")).textContent).toBe(
      "Choose a modifier.",
    );
    expect(useDictationStatus.getState().capturingShortcut).toBe(true);
    expect(mocks.save).not.toHaveBeenCalled();
  });

  it("removes one of two shortcuts", async () => {
    setup(["Fn", "Control+Alt+Space"]);
    fireEvent.click(screen.getAllByRole("button", { name: /^Remove/ })[0]!);
    await waitFor(() =>
      expect(mocks.save).toHaveBeenCalledWith(saved(["Control+Alt+Space"])),
    );
  });

  it("ignores keys until the registered shortcuts are released", async () => {
    let finish!: () => void;
    mocks.cleanup.mockReturnValue(
      new Promise<void>((resolve) => {
        finish = resolve;
      }),
    );
    setup();
    fireEvent.click(screen.getByRole("button", { name: /^Change shortcut/ }));
    await screen.findByText("Preparing…");
    press({ key: "d", code: "KeyD", ctrlKey: true });
    finish();
    await screen.findByText("Press the shortcut…");
    expect(mocks.validate).not.toHaveBeenCalled();
  });

  it("does not save a validation result after capture is cancelled", async () => {
    let finish!: (result: { status: string; data: null }) => void;
    mocks.validate.mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    setup();
    await start();
    press({ key: "d", code: "KeyD", ctrlKey: true });
    await waitFor(() => expect(mocks.validate).toHaveBeenCalled());
    press({ key: "Escape", code: "Escape" });
    finish({ status: "ok", data: null });
    await waitFor(() =>
      expect(useDictationStatus.getState().capturingShortcut).toBe(false),
    );
    expect(mocks.save).not.toHaveBeenCalled();
  });

  it("says which other shortcut uses the same keys", () => {
    mocks.settings = {
      dictation_memo_shortcut: "Alt+Shift+KeyM",
      dictation_raw_shortcut: "Shift+Alt+KeyM",
    };
    setup(undefined, "dictation_memo_shortcut");
    expect(
      screen.getByText(/is also used by “Dictate without processing”/),
    ).toBeTruthy();
  });
});
