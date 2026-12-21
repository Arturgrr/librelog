/**
 * The accent color the person picks in Settings > Appearance: it colors
 * primary buttons, switches and focus rings in place of the neutral contrast.
 */
export const ACCENT_COLORS = {
  default: null,
  blue: { light: "#2563eb", dark: "#3b82f6" },
  violet: { light: "#7c3aed", dark: "#8b5cf6" },
  pink: { light: "#db2777", dark: "#ec4899" },
  red: { light: "#dc2626", dark: "#ef4444" },
  orange: { light: "#ea580c", dark: "#f97316" },
  green: { light: "#16a34a", dark: "#22c55e" },
  teal: { light: "#0d9488", dark: "#14b8a6" },
} as const satisfies Record<string, { light: string; dark: string } | null>;

export type AccentColor = keyof typeof ACCENT_COLORS;

export function normalizeAccentColor(value: unknown): AccentColor {
  return typeof value === "string" && value in ACCENT_COLORS
    ? (value as AccentColor)
    : "default";
}

const ACCENT_PROPERTIES = ["--primary", "--primary-foreground", "--ring"];

/** Sets the accent on `root`, or takes it off for the default. */
export function applyAccentColor(
  root: HTMLElement,
  accent: AccentColor,
  dark: boolean,
) {
  const colors = ACCENT_COLORS[accent];
  if (!colors) {
    for (const property of ACCENT_PROPERTIES)
      root.style.removeProperty(property);
    return;
  }
  const color = dark ? colors.dark : colors.light;
  root.style.setProperty("--primary", color);
  root.style.setProperty("--primary-foreground", "#ffffff");
  root.style.setProperty("--ring", color);
}

let documentAccent: AccentColor = "default";

/** Sets the accent of this window, for its current light or dark look. */
export function setDocumentAccent(accent: AccentColor) {
  documentAccent = accent;
  refreshDocumentAccent();
}

/** Applies the window's accent again, after the look turns light or dark. */
export function refreshDocumentAccent() {
  const root = document.documentElement;
  applyAccentColor(root, documentAccent, root.classList.contains("dark"));
}
