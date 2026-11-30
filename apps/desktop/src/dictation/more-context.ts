import { readText } from "@tauri-apps/plugin-clipboard-manager";

import type { DictationField, ExtraContext } from "@anlg/plugin-dictation";

import { dictationsSince } from "./history/store";
import type { MoreContext } from "./refine";

/** How far back "recent dictations" reaches. */
export const RECENT_DICTATIONS_MS = 5 * 60_000;
const RECENT_DICTATIONS = 5;

/**
 * What a dictation reads as it starts for its cleanup's context, as the
 * person chose: the clipboard and their dictations of the last minutes.
 * Whatever can't be read is left out.
 */
export async function readMoreContext(
  more: MoreContext | undefined,
  {
    now = Date.now(),
    clipboard = readText,
    recent = dictationsSince,
  }: {
    now?: number;
    clipboard?: () => Promise<string>;
    recent?: (sinceMs: number, limit: number) => Promise<string[]>;
  } = {},
): Promise<Omit<ExtraContext, "selection">> {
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
