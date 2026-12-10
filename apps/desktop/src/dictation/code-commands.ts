import type { DictationMode } from "./modes";

/**
 * Code editors and terminals: a word of an app's name, bundle ID or
 * executable, any case, or a phrase in its name.
 */
const CODE_APP_WORDS = new Set([
  "code",
  "vscode",
  "vscodium",
  "codium",
  "cursor",
  "windsurf",
  "zed",
  "xcode",
  "intellij",
  "pycharm",
  "webstorm",
  "goland",
  "rustrover",
  "clion",
  "rider",
  "sublime",
  "subl",
  "nova",
  "fleet",
  "neovide",
  "emacs",
  "vim",
  "nvim",
  "gvim",
  "terminal",
  "iterm",
  "iterm2",
  "ghostty",
  "wezterm",
  "alacritty",
  "kitty",
  "warp",
  "hyper",
  "tabby",
  "konsole",
  "ptyxis",
  "tilix",
  "xterm",
  "foot",
  "powershell",
  "pwsh",
  "cmd",
  "windowsterminal",
]);
const CODE_APP_PHRASES = ["android studio", "visual studio"];

export function isCodeApp(app: { name: string; id: string | null } | null) {
  if (!app) return false;
  const names = [app.name, app.id ?? ""].map((name) => name.toLowerCase());
  return names.some(
    (name) =>
      name.split(/[^a-z0-9]+/u).some((word) => CODE_APP_WORDS.has(word)) ||
      CODE_APP_PHRASES.some((phrase) => name.includes(phrase)),
  );
}

/**
 * Whether "slash compact" and "at main dot rs" become "/compact" and
 * "@main.rs" in a dictation: as its mode says, or else while the setting is
 * on and the app in front is a code editor or a terminal.
 */
export function codeCommandsOn({
  enabled,
  mode,
  app,
}: {
  enabled: boolean;
  mode: Pick<DictationMode, "codeCommands"> | null;
  app: { name: string; id: string | null } | null;
}) {
  return mode?.codeCommands ?? (enabled && isCodeApp(app));
}
