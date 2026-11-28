// Hex's keyboard model switching (src/transcription/keyboard_model_switching.rs,
// MIT, Copyright (c) 2026 Christopher Langton): which layout change switches
// the preset, and when.

// Cycling through layouts with the system shortcut passes the ones between;
// only the layout it stops on switches.
export const KEYBOARD_SWITCH_DEBOUNCE_MS = 300;

/** `{ [layout id]: preset id }` */
export function parseKeyboardLayoutPresets(
  value: unknown,
): Record<string, string> {
  let parsed: unknown;
  try {
    parsed = typeof value === "string" ? JSON.parse(value) : value;
  } catch {
    return {};
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
  return Object.fromEntries(
    Object.entries(parsed).filter(
      (entry): entry is [string, string] =>
        !!entry[0] && typeof entry[1] === "string" && !!entry[1],
    ),
  );
}

type Settings = { enabled: boolean; layouts: Record<string, string> };

/**
 * The layout reported when switching starts is the one the user already
 * dictates with: it switches nothing, unless switching was just turned on.
 * Editing the mapping of the layout in use switches at once.
 */
export function createKeyboardLayoutSwitcher({
  settings: initial,
  onSwitch,
  debounceMs = KEYBOARD_SWITCH_DEBOUNCE_MS,
}: {
  settings: Settings;
  onSwitch: (presetId: string) => void;
  debounceMs?: number;
}) {
  let settings = initial;
  let current: string | null = null;
  // The next report switches: switching was turned on since startup.
  let switchOnReport = false;
  let timer: ReturnType<typeof setTimeout> | null = null;

  const cancel = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
  };
  const mapped = () =>
    settings.enabled && current !== null
      ? settings.layouts[current]
      : undefined;

  return {
    layoutChanged(id: string) {
      if (!settings.enabled || id === current) return;
      const first = current === null;
      current = id;
      cancel();
      if (first && !switchOnReport) return;
      switchOnReport = false;
      if (!mapped()) return;
      timer = setTimeout(() => {
        timer = null;
        const preset = mapped();
        if (preset) onSwitch(preset);
      }, debounceMs);
    },
    configure(next: Settings) {
      const before = mapped();
      const wasEnabled = settings.enabled;
      settings = next;
      if (!next.enabled) {
        cancel();
        current = null;
        switchOnReport = false;
        return;
      }
      if (!wasEnabled) {
        switchOnReport = true;
        return;
      }
      const after = mapped();
      if (after !== before) {
        cancel();
        if (after) onSwitch(after);
      }
    },
    /** A preset picked by hand wins over a switch still waiting. */
    manualChoice: cancel,
    dispose: cancel,
  };
}
