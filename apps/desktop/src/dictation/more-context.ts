import { readText } from "@tauri-apps/plugin-clipboard-manager";

import {
  commands as dictation,
  type ContextExclusions,
  type DictationField,
  type ExtraContext,
} from "@anlg/plugin-dictation";

import { dictationsSince } from "./history/store";
import type { MoreContext } from "./refine";

/** How far back "recent dictations" reaches. */
export const RECENT_DICTATIONS_MS = 5 * 60_000;
const RECENT_DICTATIONS = 5;

const EXCLUDED = "excluded";

/**
 * Whether the app or website in front is kept out of dictation context, told
 * the way a dictation mode's apps and websites are; also when it can't be told.
 */
export async function contextExcluded(exclusions: ContextExclusions | null) {
  if (!exclusions) return true;
  if (exclusions.apps.length === 0 && exclusions.websites.length === 0)
    return false;
  return dictation
    .readDictationMode([{ id: EXCLUDED, ...exclusions }])
    .then((id) => id === EXCLUDED)
    .catch(() => true);
}

/**
 * What a dictation reads as it starts for its cleanup's context, as the
 * person chose: the clipboard and their dictations of the last minutes. Only
 * a dictation whose cleanup or voice edit will use it reads anything, and
 * never in an app or website kept out of context. Whatever can't be read is
 * left out.
 */
export async function readMoreContext(
  more: MoreContext | undefined,
  {
    used,
    exclusions,
    now = Date.now(),
    clipboard = readText,
    recent = dictationsSince,
    excluded = contextExcluded,
  }: {
    used: boolean;
    exclusions: ContextExclusions | null;
    now?: number;
    clipboard?: () => Promise<string>;
    recent?: (sinceMs: number, limit: number) => Promise<string[]>;
    excluded?: (exclusions: ContextExclusions | null) => Promise<boolean>;
  },
): Promise<Omit<ExtraContext, "selection"> | null> {
  if (!used || (!more?.clipboard && !more?.recent)) return null;
  if (await excluded(exclusions)) return null;
  const [copied, dictated] = await Promise.all([
    more?.clipboard ? clipboard().catch(() => null) : null,
    more?.recent
      ? recent(now - RECENT_DICTATIONS_MS, RECENT_DICTATIONS).catch(() => [])
      : [],
  ]);
  return { clipboard: copied?.trim() ? copied : null, recent: dictated };
}

/**
 * The extra context for a dictation's cleanup, with the selected text the
 * native read allowed; null when there is none.
 */
export function extraContext(
  read: Omit<ExtraContext, "selection"> | null,
  field: DictationField | null,
): ExtraContext | null {
  const selection = field?.selectedText ?? null;
  const recent = read?.recent ?? [];
  if (!read?.clipboard && !selection && recent.length === 0) return null;
  return { clipboard: read?.clipboard ?? null, selection, recent };
}
