import type { DictationStyle, ModeRule } from "@anlg/plugin-dictation";

import type { DictationPreset } from "./presets";
import { DICTATION_STYLES, type RefineOptions } from "./refine";

import { useConfigValue } from "~/shared/config";

export const MAX_MODES = 20;
export const MAX_MODE_ENTRIES = 50;

/**
 * Most names and terms from the window that one dictation hears, as Hex's
 * Words on screen (src/dictation/screen_vocabulary.rs, MIT, Copyright (c)
 * 2026 Christopher Langton) keeps them.
 */
export const MAX_SCREEN_TERMS = 24;

/**
 * Processing for the apps and websites it lists. Each choice left null keeps
 * the setting it would replace, so a mode changes only what it sets.
 */
export type DictationMode = {
  id: string;
  name: string;
  /** App names, bundle ids or executables. */
  apps: string[];
  /** Website domains, subdomains included. */
  websites: string[];
  cleanup: boolean | null;
  /** Replaces your own cleanup instructions; empty keeps them. */
  instructions: string;
  style: DictationStyle | null;
  voicePrompt: boolean | null;
  /** The dictation preset (spoken language and speech model) it uses. */
  presetId: string | null;
  /** The cleanup prompt it uses, `"none"` for none; null keeps the active one. */
  promptId: string | null;
  /** Slash commands and file mentions by voice; null decides by the app. */
  codeCommands: boolean | null;
  /** Said first, it chooses this mode for one dictation; empty for none. */
  trigger?: string;
};

const strings = (value: unknown) =>
  Array.isArray(value)
    ? value
        .filter((entry): entry is string => typeof entry === "string")
        .map((entry) => entry.trim())
        .filter(Boolean)
        .slice(0, MAX_MODE_ENTRIES)
    : [];

const choice = (value: unknown) => (typeof value === "boolean" ? value : null);

export function parseDictationModes(value: unknown): DictationMode[] {
  let parsed: unknown;
  try {
    parsed = typeof value === "string" ? JSON.parse(value) : value;
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  return parsed
    .flatMap((entry): DictationMode[] => {
      if (!entry || typeof entry !== "object") return [];
      const mode = entry as Record<string, unknown>;
      if (typeof mode.id !== "string" || !mode.id) return [];
      return [
        {
          id: mode.id,
          name: typeof mode.name === "string" ? mode.name : "",
          apps: strings(mode.apps),
          websites: strings(mode.websites),
          cleanup: choice(mode.cleanup),
          instructions:
            typeof mode.instructions === "string" ? mode.instructions : "",
          style: DICTATION_STYLES.find((style) => style === mode.style) ?? null,
          voicePrompt: choice(mode.voicePrompt),
          presetId:
            typeof mode.presetId === "string" && mode.presetId
              ? mode.presetId
              : null,
          promptId:
            typeof mode.promptId === "string" && mode.promptId
              ? mode.promptId
              : null,
          codeCommands: choice(mode.codeCommands),
          trigger: typeof mode.trigger === "string" ? mode.trigger.trim() : "",
        },
      ];
    })
    .slice(0, MAX_MODES);
}

export function useDictationModes(): DictationMode[] {
  return parseDictationModes(useConfigValue("dictation_modes"));
}

const spokenWords = (text: string) =>
  text
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean);

/**
 * The mode whose spoken word starts `text`, with the rest of the text; null
 * when none does. The word must be followed by more words, so a dictation
 * that is only the word is typed.
 */
export function spokenMode(
  text: string,
  modes: readonly DictationMode[],
): { mode: DictationMode; text: string } | null {
  const said = spokenWords(text);
  for (const mode of modes) {
    const trigger = spokenWords(mode.trigger ?? "");
    if (
      trigger.length === 0 ||
      said.length <= trigger.length ||
      trigger.some((word, index) => said[index] !== word)
    )
      continue;
    // Drop the trigger's words and what separates them from the rest.
    const pattern = new RegExp(
      `^[^\\p{L}\\p{N}]*${trigger
        .map(() => "[\\p{L}\\p{M}\\p{N}]+")
        .join("[^\\p{L}\\p{N}]+")}[^\\p{L}\\p{N}]*`,
      "u",
    );
    const rest = text.normalize("NFD").replace(pattern, "").normalize("NFC");
    if (!rest) continue;
    return { mode, text: rest.charAt(0).toUpperCase() + rest.slice(1) };
  }
  return null;
}

/** What the native side chooses a mode by; a mode with neither is never chosen. */
export function modeRules(modes: readonly DictationMode[]): ModeRule[] {
  return modes
    .filter((mode) => mode.apps.length > 0 || mode.websites.length > 0)
    .map(({ id, apps, websites }) => ({ id, apps, websites }));
}

/** The dictation's choices with what `mode` sets in place of yours. */
export function withMode(
  options: RefineOptions,
  mode: DictationMode | null,
): RefineOptions {
  if (!mode) return options;
  return {
    ...options,
    cleanup: mode.cleanup ?? options.cleanup,
    instructions: mode.instructions.trim() || options.instructions,
    style: mode.style ?? options.style,
    voicePrompt: mode.voicePrompt ?? options.voicePrompt,
  };
}

/** The speech model selected now, and the preset it was picked as, if any. */
export type SpeechSelection = {
  provider: string;
  model: string;
  presetId: string;
};

/**
 * The selection to go back to once a dictation is in an app without a mode
 * model, and the one a mode switched to, which tells whether it is still in
 * use or the person has picked another since.
 */
export type ModeRestore = {
  to: SpeechSelection;
  applied: { provider: string; model: string };
};

export function parseModeRestore(value: unknown): ModeRestore | null {
  let parsed: unknown;
  try {
    parsed = typeof value === "string" && value ? JSON.parse(value) : value;
  } catch {
    return null;
  }
  if (!parsed || typeof parsed !== "object") return null;
  const { to, applied } = parsed as Record<string, unknown>;
  const text = (record: unknown, key: string) =>
    record &&
    typeof record === "object" &&
    typeof (record as Record<string, unknown>)[key] === "string"
      ? ((record as Record<string, unknown>)[key] as string)
      : null;
  const provider = text(to, "provider");
  const model = text(to, "model");
  const appliedProvider = text(applied, "provider");
  const appliedModel = text(applied, "model");
  if (!provider || !model || !appliedProvider || !appliedModel) return null;
  return {
    to: { provider, model, presetId: text(to, "presetId") ?? "" },
    applied: { provider: appliedProvider, model: appliedModel },
  };
}

export type ModelSwitch =
  | { type: "keep"; restore: ModeRestore | null }
  | { type: "switch"; to: SpeechSelection; restore: ModeRestore | null };

const same = (
  a: { provider: string; model: string },
  b: { provider: string; model: string },
) => a.provider === b.provider && a.model === b.model;

/**
 * The speech model a dictation starting in `mode` records with: the mode's
 * preset, or, in an app without one, the selection a mode switched away
 * from, while the mode's choice is still the one in use. A model the person
 * picked since is never switched away from. Also says what to remember to go
 * back to.
 */
export function modelSwitchAtStart({
  mode,
  presets,
  selection,
  restore,
}: {
  mode: DictationMode | null;
  presets: readonly DictationPreset[];
  selection: SpeechSelection;
  restore: ModeRestore | null;
}): ModelSwitch {
  // Picked by hand since a mode switched: that is now the person's own.
  const ownRestore =
    restore && same(restore.applied, selection) ? restore : null;
  const preset = mode?.presetId
    ? presets.find((preset) => preset.id === mode.presetId)
    : undefined;
  if (preset) {
    if (same(preset, selection)) return { type: "keep", restore: ownRestore };
    return {
      type: "switch",
      to: {
        provider: preset.provider,
        model: preset.model,
        presetId: preset.id,
      },
      restore: {
        to: ownRestore?.to ?? selection,
        applied: { provider: preset.provider, model: preset.model },
      },
    };
  }
  if (ownRestore && !same(ownRestore.to, selection)) {
    return { type: "switch", to: ownRestore.to, restore: null };
  }
  return { type: "keep", restore: null };
}
