import { commands } from "~/types/tauri.gen";

// What someone would miss if localStorage were gone: Rust keeps a copy in the
// data folder, for a webview whose storage was lost and for a front end with
// none. Left out: copies of settings, what lasts a day, unfinished onboarding
// and the devtools. See docs/design/native-upgrade.mdx.
const KEYS = [
  "librelog:collapsed-folders",
  "librelog:sidebar-expanded",
  "librelog:list-width",
  "librelog.last-screen",
  "librelog.template-picker.recent-emojis",
  "librelog:dismissed-saved-capture-audio-prompts",
  "librelog:agent-notices-seen",
] as const;

const SAVE_DELAY_MS = 500;

let mirroring = false;
let timer: ReturnType<typeof setTimeout> | null = null;

export function setWebviewState(key: (typeof KEYS)[number], value: string) {
  window.localStorage.setItem(key, value);
  scheduleSave();
}

function currentValues(): Record<string, string> {
  return Object.fromEntries(
    KEYS.flatMap((key) => {
      const value = window.localStorage.getItem(key);
      return value === null ? [] : [[key, value]];
    }),
  );
}

function scheduleSave() {
  if (!mirroring) return;
  if (timer) clearTimeout(timer);
  timer = setTimeout(() => void flushWebviewState(), SAVE_DELAY_MS);
}

export async function flushWebviewState(): Promise<void> {
  if (!timer) return;
  clearTimeout(timer);
  timer = null;
  try {
    const saved = await commands.saveWebviewState(currentValues());
    if (saved.status === "error") throw new Error(saved.error);
  } catch (error) {
    console.error("[webview-state] failed to save", error);
  }
}

/**
 * Starts the copy, in the main window only; the others' changes arrive as
 * `storage` events. Fills an empty localStorage from it first: true when it
 * did, and the page has to load again, since stores read it as they load.
 */
export async function initializeWebviewState(): Promise<boolean> {
  try {
    const loaded = await commands.loadWebviewState();
    if (loaded.status === "error") throw new Error(loaded.error);
    if (Object.keys(currentValues()).length === 0) {
      for (const key of KEYS) {
        const value = loaded.data?.[key];
        if (value !== undefined) window.localStorage.setItem(key, value);
      }
      if (Object.keys(currentValues()).length > 0) return true;
    }
    mirroring = true;
    window.addEventListener("storage", scheduleSave);
    scheduleSave();
  } catch (error) {
    console.error("[webview-state] failed to load", error);
  }
  return false;
}
