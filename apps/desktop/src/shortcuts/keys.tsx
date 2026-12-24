import { useLingui } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import { Kbd } from "@anlg/ui/components/ui/kbd";

export const DOUBLE_TAP_PREFIX = "DoubleTap+";
const MODIFIER_ALIASES: Record<string, string> = {
  ctrl: "control",
  option: "alt",
  meta: "super",
  command: "super",
  cmd: "super",
};
// Each modifier's name for either side, then its left and right keys.
const MODIFIER_SIDES = [
  ["Control", "ControlLeft", "ControlRight"],
  ["Alt", "AltLeft", "AltRight"],
  ["Shift", "ShiftLeft", "ShiftRight"],
  ["Super", "MetaLeft", "MetaRight"],
] as const;
const MODIFIER_TOKENS = new Set([
  "fn",
  ...MODIFIER_SIDES.flat().map((token) => token.toLowerCase()),
]);
export function isDoubleTapShortcut(shortcut: string) {
  return shortcut.startsWith(DOUBLE_TAP_PREFIX);
}

export function shortcutKeys(shortcut: string) {
  return isDoubleTapShortcut(shortcut)
    ? [shortcut.slice(DOUBLE_TAP_PREFIX.length), "DoubleTap"]
    : shortcut.split("+");
}

// Shortcuts that differ only in the order or spelling of their modifiers are
// the same shortcut.
export function shortcutIdentity(shortcut: string) {
  if (isDoubleTapShortcut(shortcut)) return shortcut;
  const parts = shortcut
    .toLowerCase()
    .split("+")
    .map((part) => MODIFIER_ALIASES[part] ?? part);
  const last = parts[parts.length - 1];
  const key = last && !MODIFIER_TOKENS.has(last) ? parts.pop() : undefined;
  return [...[...new Set(parts)].sort(), ...(key ? [key] : [])].join("+");
}

// The modifier keys held together and released with nothing else, as a
// shortcut: one key keeps its side, a modifier held on both sides keeps
// both, and any other modifier of several is either side, so ⌥⌘ works from
// either hand.
export function modifierChord(codes: string[]) {
  const held = [...new Set(codes)];
  if (held.length === 1) return held[0];
  const parts = MODIFIER_SIDES.flatMap(([either, left, right]) => {
    const sides = [left, right].filter((code) => held.includes(code));
    if (sides.length === 2) return sides;
    return sides.length === 1 ? [either] : [];
  });
  return [...parts, ...(held.includes("Fn") ? ["Fn"] : [])].join("+");
}

// A shortcut of one modifier alone, by its sides: the side picker swaps it.
export function lonelyModifier(shortcut: string) {
  return MODIFIER_SIDES.find((sides) =>
    (sides as readonly string[]).includes(shortcut),
  );
}

/** Modifiers that can be told apart while held alone; Fn can't. */
export function onlyModifiers(shortcut: string) {
  const parts = shortcut.toLowerCase().split("+");
  return parts.every((part) => part !== "fn" && MODIFIER_TOKENS.has(part));
}

export function useKeyLabel() {
  const { t } = useLingui();
  const mac = platform() === "macos";
  const labels: Record<string, string> = {
    Control: mac ? "⌃" : "Ctrl",
    Alt: mac ? "⌥" : "Alt",
    Shift: mac ? "⇧" : "Shift",
    Super: mac ? "⌘" : "Super",
    Meta: mac ? "⌘" : "Super",
    Fn: t`Fn / Globe`,
    RightCommand: t`Right Command`,
    CapsLock: t`⇪ Caps Lock`,
    DoubleTap: "×2",
    ArrowLeft: "←",
    ArrowRight: "→",
    ArrowUp: "↑",
    ArrowDown: "↓",
  };
  for (const [either, left, right] of MODIFIER_SIDES) {
    const name = labels[either];
    labels[left] = mac ? `L${name}` : t`Left ${name}`;
    labels[right] = mac ? `R${name}` : t`Right ${name}`;
  }
  return (key: string) => {
    const button = /^Mouse(\d+)$/.exec(key)?.[1];
    if (button) return t`Mouse ${button}`;
    return labels[key] ?? key.replace(/^(Key|Digit)/, "");
  };
}

export function ShortcutKeys({ keys }: { keys: string[] }) {
  const label = useKeyLabel();
  return (
    <span className="inline-flex items-center gap-0.5">
      {keys.map((key) => (
        <Kbd key={key}>{label(key)}</Kbd>
      ))}
    </span>
  );
}
