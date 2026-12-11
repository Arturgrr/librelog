import {
  SETTING_DEFINITIONS,
  type SettingKey,
  type SettingValues,
} from "~/settings/schema";

// Text settings that only ever name a choice. Every other text setting can
// hold the user's own words (prompts, about me, folders, phrases), so it is
// left out; API keys live with the providers and never reach this list.
const CHOICE_SETTINGS = new Set<string>([
  "current_llm_provider",
  "current_llm_model",
  "current_stt_provider",
  "current_stt_model",
  "ai_language",
  "spoken_languages",
  "theme",
  "audio_retention",
  "dictation_output_mode",
]);

const isShortcut = (key: string) => /_shortcuts?$|_shortcut_/.test(key);

/**
 * The user's settings as `key: value` lines for the help chat: every
 * on/off and number setting, shortcuts and the few text settings that name
 * a choice. `values` holds what is stored; the rest show their defaults.
 */
export function describeSettings(values: SettingValues) {
  const lines: string[] = [];
  for (const [key, definition] of Object.entries(SETTING_DEFINITIONS)) {
    const value =
      values[key as SettingKey] ??
      ("default" in definition ? definition.default : undefined);
    if (value === "" || typeof value !== definition.type) continue;
    if (definition.type === "string") {
      if (!CHOICE_SETTINGS.has(key) && !isShortcut(key)) continue;
      if (String(value).length > 200) continue;
    }
    lines.push(`${key}: ${String(value)}`);
  }
  return lines.join("\n");
}
