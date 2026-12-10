type ModifierFlag = "ctrlKey" | "altKey" | "shiftKey" | "metaKey";

const MODIFIERS: Record<string, ModifierFlag> = {
  control: "ctrlKey",
  ctrl: "ctrlKey",
  alt: "altKey",
  option: "altKey",
  shift: "shiftKey",
  super: "metaKey",
  meta: "metaKey",
  command: "metaKey",
  cmd: "metaKey",
};

/**
 * Splits a recorded shortcut such as `Control+Shift+KeyK` into its modifiers
 * and key code; null for one a window can't match, such as a double tap, a
 * mouse button or modifiers alone.
 */
export function parseInAppShortcut(shortcut: string) {
  if (!shortcut || shortcut.startsWith("DoubleTap+")) return null;
  const parts = shortcut.split("+");
  const code = parts.pop();
  if (!code || /^Mouse\d+$/.test(code)) return null;
  if (
    MODIFIERS[code.toLowerCase()] ||
    /^(Control|Alt|Shift|Meta)(Left|Right)$/.test(code)
  )
    return null;
  const flags = new Set<ModifierFlag>();
  for (const part of parts) {
    const flag = MODIFIERS[part.toLowerCase()];
    if (!flag) return null;
    flags.add(flag);
  }
  return { code, flags };
}

/** Whether `event` presses `shortcut`, with exactly its modifiers. */
export function matchesInAppShortcut(
  event: Pick<KeyboardEvent, "code" | ModifierFlag>,
  shortcut: string,
) {
  const parsed = parseInAppShortcut(shortcut);
  if (!parsed || event.code !== parsed.code) return false;
  return (["ctrlKey", "altKey", "shiftKey", "metaKey"] as const).every(
    (flag) => event[flag] === parsed.flags.has(flag),
  );
}

/**
 * Whether `event` should open the palette: a shortcut without Ctrl or ⌘,
 * such as Shift+A, still types its character into a text field.
 */
export function opensCommandPalette(
  event: Pick<KeyboardEvent, "code" | "repeat" | "target" | ModifierFlag>,
  shortcut: string,
) {
  if (event.repeat || !matchesInAppShortcut(event, shortcut)) return false;
  if (event.ctrlKey || event.metaKey) return true;
  const target = event.target;
  return !(
    target instanceof HTMLElement &&
    (target.isContentEditable ||
      target.closest("input, textarea, select, [contenteditable]") !== null)
  );
}
