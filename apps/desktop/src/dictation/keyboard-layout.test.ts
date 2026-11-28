import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  createKeyboardLayoutSwitcher,
  KEYBOARD_SWITCH_DEBOUNCE_MS,
  parseKeyboardLayoutPresets,
} from "./keyboard-layout";

const layouts = { us: "english", br: "portuguese" };

function setup(enabled = true) {
  const onSwitch = vi.fn<(presetId: string) => void>();
  const switcher = createKeyboardLayoutSwitcher({
    settings: { enabled, layouts },
    onSwitch,
  });
  return { switcher, onSwitch };
}

describe("keyboard layout switching", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("switches to the layout cycling stops on, after the debounce, and not to the startup one", () => {
    const { switcher, onSwitch } = setup();
    switcher.layoutChanged("us");
    vi.advanceTimersByTime(KEYBOARD_SWITCH_DEBOUNCE_MS * 2);
    expect(onSwitch).not.toHaveBeenCalled();

    switcher.layoutChanged("br");
    vi.advanceTimersByTime(100);
    switcher.layoutChanged("fr");
    vi.advanceTimersByTime(100);
    switcher.layoutChanged("us");
    vi.advanceTimersByTime(KEYBOARD_SWITCH_DEBOUNCE_MS - 1);
    expect(onSwitch).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(onSwitch.mock.calls).toEqual([["english"]]);
  });

  it("switches on the first report once turned on, and stops when turned off", () => {
    const { switcher, onSwitch } = setup(false);
    switcher.layoutChanged("br");
    switcher.configure({ enabled: true, layouts });
    switcher.layoutChanged("br");
    vi.advanceTimersByTime(KEYBOARD_SWITCH_DEBOUNCE_MS);
    expect(onSwitch.mock.calls).toEqual([["portuguese"]]);

    switcher.layoutChanged("us");
    switcher.configure({ enabled: false, layouts });
    vi.advanceTimersByTime(KEYBOARD_SWITCH_DEBOUNCE_MS);
    expect(onSwitch.mock.calls).toEqual([["portuguese"]]);
  });

  it("a preset picked by hand cancels the waiting switch until the layout changes again", () => {
    const { switcher, onSwitch } = setup();
    switcher.layoutChanged("us");
    switcher.layoutChanged("br");
    switcher.manualChoice();
    switcher.layoutChanged("br");
    vi.advanceTimersByTime(KEYBOARD_SWITCH_DEBOUNCE_MS);
    expect(onSwitch).not.toHaveBeenCalled();
  });

  it("editing the mapping of the layout in use switches at once; other edits do not", () => {
    const { switcher, onSwitch } = setup();
    switcher.layoutChanged("br");
    switcher.configure({
      enabled: true,
      layouts: { ...layouts, fr: "french" },
    });
    expect(onSwitch).not.toHaveBeenCalled();
    switcher.configure({
      enabled: true,
      layouts: { ...layouts, br: "french" },
    });
    expect(onSwitch.mock.calls).toEqual([["french"]]);
  });

  it("drops malformed mappings", () => {
    expect(
      parseKeyboardLayoutPresets('{"us":"english","br":3,"":"x","fr":""}'),
    ).toEqual({ us: "english" });
    expect(parseKeyboardLayoutPresets("[]")).toEqual({});
    expect(parseKeyboardLayoutPresets("{")).toEqual({});
  });
});
