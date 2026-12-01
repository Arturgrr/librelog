import { t } from "@lingui/core/macro";

import { commands as notificationCommands } from "@anlg/plugin-notification";

import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue } from "~/shared/config";

export type DictationChange = {
  type: "same" | "removed" | "added";
  text: string;
};

// Longer dictations aren't compared word by word: the table would grow too
// large for a notification anyway.
const MAX_WORDS = 600;
const MAX_EDITS = 4;
const NOTIFICATION_SECONDS = 8;

/** A word's letters and digits, lowercase, so "So," and "so" read alike. */
function bare(word: string) {
  const letters = word.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
  return letters || word;
}

/**
 * What changed from the words as heard to the words typed, word by word.
 * A word that only changed its case or punctuation counts as the same, in
 * its typed form. Null when either is too long to compare.
 */
export function dictationChanges(
  heard: string,
  typed: string,
): DictationChange[] | null {
  const from = heard.split(/\s+/u).filter(Boolean);
  const to = typed.split(/\s+/u).filter(Boolean);
  if (from.length > MAX_WORDS || to.length > MAX_WORDS) return null;
  const a = from.map(bare);
  const b = to.map(bare);
  // Longest common subsequence, filled from the end.
  const width = b.length + 1;
  const kept = new Uint16Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      kept[i * width + j] =
        a[i] === b[j]
          ? kept[(i + 1) * width + j + 1] + 1
          : Math.max(kept[(i + 1) * width + j], kept[i * width + j + 1]);
    }
  }
  const changes: DictationChange[] = [];
  const push = (type: DictationChange["type"], text: string) => {
    const last = changes[changes.length - 1];
    if (last?.type === type) last.text += ` ${text}`;
    else changes.push({ type, text });
  };
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      push("same", to[j]);
      i++;
      j++;
    } else if (
      i < a.length &&
      (j === b.length || kept[(i + 1) * width + j] >= kept[i * width + j + 1])
    ) {
      push("removed", from[i]);
      i++;
    } else {
      push("added", to[j]);
      j++;
    }
  }
  return changes;
}

/**
 * The edits in `changes` as one line: removed words, added words, and
 * replaced words with an arrow, the first few of them. Empty when only case
 * or punctuation changed.
 */
export function describeChanges(changes: DictationChange[]): string {
  const edits: string[] = [];
  for (let index = 0; index < changes.length; index++) {
    const change = changes[index];
    if (change.type === "same") continue;
    const next = changes[index + 1];
    if (change.type === "removed" && next?.type === "added") {
      edits.push(`“${change.text}” → “${next.text}”`);
      index++;
    } else if (change.type === "removed") {
      edits.push(`− “${change.text}”`);
    } else {
      edits.push(`+ “${change.text}”`);
    }
  }
  if (edits.length <= MAX_EDITS) return edits.join(" · ");
  const more = edits.length - MAX_EDITS;
  return [...edits.slice(0, MAX_EDITS), t`and ${more} more`].join(" · ");
}

/**
 * Shows what cleanup and spoken commands changed in a dictation, while "Show
 * what changed" is on and the typed text differs from what was heard.
 */
export async function showDictationChanges(heard: string, typed: string) {
  const stored = await getStoredSettingValues();
  if (!resolveConfigValue("dictation_show_changes", stored)) return;
  if (heard.trim() === typed.trim()) return;
  const changes = dictationChanges(heard, typed);
  if (!changes) return;
  const message =
    describeChanges(changes) || t`Fixed punctuation and capitalization.`;
  const result = await notificationCommands.showNotification({
    key: `dictation-changes:${crypto.randomUUID()}`,
    title: t`What cleanup changed`,
    message,
    timeout: { secs: NOTIFICATION_SECONDS, nanos: 0 },
    source: null,
    start_time: null,
    participants: null,
    event_details: null,
    action_label: null,
    action: null,
    action_menu: null,
    action_variant: null,
    options: null,
    footer: null,
    icon: null,
  });
  if (result.status === "error") throw new Error(result.error);
}
