import { refreshDocumentAccent } from "./accent";
import { resolveIsDarkMode, type ThemePreference } from "./resolve";

import { getStoredSettingValues, setSettingValue } from "~/settings/queries";

const THEME_STORAGE_KEY = "librelog-theme";
const THEME_BOOTSTRAP_TIMEOUT_MS = 150;

/** Keep `public/theme-boot.js` aligned with normalizeThemePreference + resolveIsDarkMode. */

export function readStoredThemePreference(): ThemePreference {
  return normalizeThemePreference(localStorage.getItem(THEME_STORAGE_KEY));
}

export function normalizeThemePreference(
  stored: string | null,
): ThemePreference {
  if (stored === "light" || stored === "dark" || stored === "system") {
    return stored;
  }
  return "system";
}

/** Nothing stored yet is a new install, which opens dark whatever the system. */
function bootThemePreference(stored: string | null): ThemePreference {
  return stored === null ? "dark" : normalizeThemePreference(stored);
}

export function resolveBootIsDark(
  stored: string | null,
  prefersDark: boolean,
): boolean {
  return resolveIsDarkMode(bootThemePreference(stored), prefersDark);
}

export function writeStoredThemePreference(theme: ThemePreference): void {
  try {
    localStorage.setItem(THEME_STORAGE_KEY, theme);
  } catch {
    // Ignore unavailable storage in tests or restricted webviews.
  }
}

export function applyDocumentTheme(
  theme: ThemePreference,
  prefersDark = window.matchMedia("(prefers-color-scheme: dark)").matches,
): boolean {
  const isDark = resolveIsDarkMode(theme, prefersDark);
  document.documentElement.classList.toggle("dark", isDark);
  refreshDocumentAccent();
  return isDark;
}

async function loadThemeFromSettings(): Promise<void> {
  try {
    const stored = await getStoredSettingValues();
    const saved = stored.hasValues.has("theme")
      ? (stored.values.theme ?? null)
      : null;
    const newInstall =
      saved === null && localStorage.getItem(THEME_STORAGE_KEY) === null;
    // Kept as the choice, so it stays dark until changed in Appearance.
    if (newInstall) await setSettingValue("theme", "dark");
    const preference = newInstall ? "dark" : normalizeThemePreference(saved);
    applyDocumentTheme(preference);
    writeStoredThemePreference(preference);
  } catch {
    // Non-Tauri dev sessions can skip persisted theme bootstrap.
  }
}

export async function bootstrapThemeFromSettings({
  timeoutMs = THEME_BOOTSTRAP_TIMEOUT_MS,
}: {
  timeoutMs?: number;
} = {}): Promise<void> {
  const themeLoad = loadThemeFromSettings();

  if (timeoutMs <= 0) {
    await themeLoad;
    return;
  }

  await Promise.race([
    themeLoad,
    new Promise<void>((resolve) => setTimeout(resolve, timeoutMs)),
  ]);
}
