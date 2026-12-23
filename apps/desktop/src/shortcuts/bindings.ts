import type { ShortcutMode } from "@anlg/plugin-shortcut";

import { shortcutIdentity } from "./keys";
import {
  availableShortcuts,
  heldInContext,
  shortcutDefinition,
  type ShortcutDefinition,
  type ShortcutKey,
  SHORTCUTS,
} from "./registry";

import { parseDictationPresets } from "~/dictation/presets";
import {
  dictationShortcutEntries,
  isHandsFree,
} from "~/dictation/shortcut-modes";
import { getStoredSettingValues, setSettingValues } from "~/settings/queries";
import {
  SETTING_DEFINITIONS,
  type SettingKey,
  type SettingValues,
} from "~/settings/schema";
import {
  resolveConfigValues,
  useConfigValue,
  useConfigValues,
} from "~/shared/config";

export const MAX_SHORTCUTS = 6;

/** One way to press a shortcut; only dictation's have a mode. */
export type Binding = { shortcut: string; mode?: ShortcutMode };
export type ShortcutState = { on: boolean; bindings: Binding[] };

type Saved = Partial<Record<string, { more?: string[]; off?: Binding[] }>>;
type Values = Partial<Record<SettingKey, unknown>>;

const VALUE_KEYS = [
  ...new Set<SettingKey>([
    "shortcut_bindings",
    "dictation_shortcut_modes",
    "dictation_hands_free",
    ...SHORTCUTS.flatMap(({ key, switchKey, featureKey }) =>
      [key, switchKey, featureKey].flatMap((name) => (name ? [name] : [])),
    ),
  ]),
];

function parseSaved(value: unknown): Saved {
  if (typeof value !== "string") return {};
  try {
    const parsed: unknown = JSON.parse(value);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed)
      ? (parsed as Saved)
      : {};
  } catch {
    return {};
  }
}

function savedBindings(saved: Saved, key: string) {
  const entry = saved[key];
  const strings = Array.isArray(entry?.more)
    ? entry.more.filter((value) => typeof value === "string" && value)
    : [];
  const off = Array.isArray(entry?.off)
    ? entry.off.filter((binding) => typeof binding?.shortcut === "string")
    : null;
  return { more: strings, off };
}

function storedShortcut(values: Values, key: SettingKey) {
  const value = values[key];
  return typeof value === "string" ? value : "";
}

export function defaultBindings(key: ShortcutKey): Binding[] {
  if (key === "dictation_shortcuts")
    return (JSON.parse(SETTING_DEFINITIONS[key].default) as string[]).map(
      (shortcut) => ({ shortcut, mode: "tap" }),
    );
  const fallback = SETTING_DEFINITIONS[key].default;
  return fallback ? [{ shortcut: fallback }] : [];
}

/**
 * A shortcut's keys and whether it is on. The setting holds the first one,
 * so everything that reads it keeps working; the rest live beside it. An
 * empty setting is unbound, but for those taken only in context, whose empty
 * setting has always meant their default.
 */
export function readShortcut(
  definition: ShortcutDefinition & { key: ShortcutKey },
  values: Values,
): ShortcutState {
  const { key, kind, switchKey } = definition;
  const { more, off } = savedBindings(
    parseSaved(values.shortcut_bindings),
    key,
  );
  if (key === "dictation_shortcuts") {
    const bindings = dictationShortcutEntries(
      (values.dictation_shortcuts as string[] | undefined) ?? [],
      (values.dictation_shortcut_modes as string[] | undefined) ?? [],
      values.dictation_hands_free === true,
    );
    return bindings.length > 0
      ? { on: true, bindings }
      : { on: false, bindings: off ?? [] };
  }
  const main = storedShortcut(values, key);
  if (!main && off) return { on: false, bindings: off };
  const first = main
    ? [{ shortcut: main }]
    : heldInContext(kind)
      ? defaultBindings(key)
      : [];
  const bindings = [...first, ...more.map((shortcut) => ({ shortcut }))];
  return {
    on: bindings.length > 0 && (!switchKey || values[switchKey] === true),
    bindings,
  };
}

/** The settings that hold `next`. */
export function writeShortcut(
  definition: ShortcutDefinition & { key: ShortcutKey },
  next: ShortcutState,
  values: Values,
): SettingValues {
  const { key, switchKey } = definition;
  const bindings = next.bindings.slice(0, MAX_SHORTCUTS);
  const saved = parseSaved(values.shortcut_bindings);
  // A shortcut with a switch of its own keeps its keys where they are.
  const on = bindings.length > 0 && (next.on || Boolean(switchKey));
  const { [key]: _, ...others } = saved;
  const rest = bindings.slice(1).map(({ shortcut }) => shortcut);
  const list = key === "dictation_shortcuts";
  const entry = !on
    ? { off: bindings }
    : rest.length > 0 && !list
      ? { more: rest }
      : null;
  const result: SettingValues = {
    shortcut_bindings: JSON.stringify(
      entry ? { ...others, [key]: entry } : others,
    ),
  };
  if (list) {
    const entries = on ? bindings : [];
    result.dictation_shortcuts = JSON.stringify(
      entries.map(({ shortcut }) => shortcut),
    );
    result.dictation_shortcut_modes = JSON.stringify(
      entries.map(({ mode }) => mode ?? "tap"),
    );
    // Builds before modes read only the first shortcut and this switch.
    if (entries[0]) {
      result.dictation_shortcut = entries[0].shortcut;
      result.dictation_hands_free = isHandsFree(entries[0].mode ?? "tap");
    }
    return result;
  }
  (result as Record<string, unknown>)[key] = on ? bindings[0]!.shortcut : "";
  if (switchKey)
    (result as Record<string, unknown>)[switchKey] =
      next.on && bindings.length > 0;
  return result;
}

export function useShortcutStates() {
  const values: Values = useConfigValues(VALUE_KEYS);
  return new Map(
    SHORTCUTS.map((definition) => [
      definition.key,
      readShortcut(definition, values),
    ]),
  );
}

/** The keys that work now, without those of a shortcut turned off. */
export function useShortcutKeys(key: ShortcutKey): string[] {
  const { on, bindings } = readShortcut(
    shortcutDefinition(key),
    useConfigValues(VALUE_KEYS),
  );
  return on ? bindings.map(({ shortcut }) => shortcut) : [];
}

export async function saveShortcut(
  key: ShortcutKey,
  change: (current: ShortcutState) => ShortcutState,
) {
  const values = resolveConfigValues(
    VALUE_KEYS,
    await getStoredSettingValues(),
  );
  const definition = shortcutDefinition(key);
  await setSettingValues(
    writeShortcut(definition, change(readShortcut(definition, values)), values),
  );
}

/**
 * The shortcuts that also use a key of each one, by its setting. Keys taken
 * only in context, and those of a feature turned off, fight with nothing.
 */
export function shortcutConflicts(
  states: ReadonlyMap<ShortcutKey, ShortcutState>,
  featureOn: (key: SettingKey) => boolean,
) {
  const users = new Map<string, ShortcutKey[]>();
  for (const { key, kind, featureKey } of availableShortcuts()) {
    const state = states.get(key);
    if (!state?.on || heldInContext(kind)) continue;
    if (featureKey && !featureOn(featureKey)) continue;
    for (const { shortcut } of state.bindings) {
      const identity = shortcutIdentity(shortcut);
      users.set(identity, [...(users.get(identity) ?? []), key]);
    }
  }
  const conflicts = new Map<
    ShortcutKey,
    { shortcut: string; other: ShortcutKey }
  >();
  for (const { key } of SHORTCUTS)
    for (const { shortcut } of states.get(key)?.bindings ?? []) {
      const keys = users.get(shortcutIdentity(shortcut));
      const other = keys?.includes(key)
        ? keys.find((candidate) => candidate !== key)
        : undefined;
      if (other && !conflicts.has(key)) conflicts.set(key, { shortcut, other });
    }
  return conflicts;
}

export function useShortcutConflicts() {
  const states = useShortcutStates();
  const features = useConfigValues(VALUE_KEYS) as Values;
  return shortcutConflicts(states, (key) => features[key] === true);
}

/**
 * The other shortcuts of the features that register one of their own, for
 * the app to register beside its actions; each does what its first does.
 */
export function useAlternativeShortcuts() {
  const values: Values = useConfigValues(VALUE_KEYS);
  const presets = parseDictationPresets(useConfigValue("dictation_presets"));
  return availableShortcuts().flatMap((definition) => {
    const { alternative, featureKey, key } = definition;
    if (!alternative || (featureKey && values[featureKey] !== true)) return [];
    // With one preset there is nothing to switch to.
    if (key === "dictation_preset_shortcut" && presets.length < 2) return [];
    const { on, bindings } = readShortcut(definition, values);
    if (!on) return [];
    return bindings.slice(1).map(({ shortcut }) => ({
      id: `alternative:${alternative}`,
      shortcut,
    }));
  });
}
