import { t } from "@lingui/core/macro";

import { commands as dictation } from "@anlg/plugin-dictation";

import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue } from "~/shared/config";

// Past this, the person has moved on and an undo would surprise them.
export const UNDO_WINDOW_MS = 5 * 60_000;

let last: { text: string; at: number } | null = null;

/** The text the last dictation typed, or null when it can't be undone. */
export function rememberInsertion(text: string | null, now = Date.now()) {
  last = text ? { text, at: now } : null;
}

/** What an undo would erase now, if anything. */
export function undoableInsertion(now = Date.now()): string | null {
  if (!last || now - last.at > UNDO_WINDOW_MS) return null;
  return last.text;
}

/**
 * Erases the last dictation from the field it went into, only while it still
 * sits right before the cursor; the native side checks the field first.
 * Returns a notice for the person when nothing was erased.
 */
export async function undoLastDictation(): Promise<string | null> {
  const text = undoableInsertion();
  if (!text) return t`There's no dictation to undo.`;
  const exclusions = resolveConfigValue(
    "dictation_context_exclusions",
    await getStoredSettingValues(),
  );
  const result = await dictation.undoDictation(text, exclusions);
  if (result.status === "error") return result.error;
  last = null;
  return null;
}
