// The range and toggle rules follow Hex's History selection
// (src/rune_ui/history/selection.rs, MIT, Copyright (c) 2026 Christopher Langton).

import type { DictationEntry } from "./store";

export type HistorySelection = { ids: string[]; anchor: string | null };

export const EMPTY_SELECTION: HistorySelection = { ids: [], anchor: null };

/**
 * A press on entry `id`. Shift selects every row from the anchor through
 * `id` in `visible` (newest first), either way round; otherwise the row
 * toggles and becomes the anchor.
 */
export function selectDictation(
  selection: HistorySelection,
  id: string,
  { range }: { range: boolean },
  visible: string[],
): HistorySelection {
  const from = selection.anchor ? visible.indexOf(selection.anchor) : -1;
  const to = visible.indexOf(id);
  if (range && from !== -1 && to !== -1) {
    const [start, end] = from <= to ? [from, to] : [to, from];
    return { ids: visible.slice(start, end + 1), anchor: selection.anchor };
  }
  return {
    ids: selection.ids.includes(id)
      ? selection.ids.filter((selected) => selected !== id)
      : [...selection.ids, id],
    anchor: id,
  };
}

/** The texts of `entries`, listed newest first, joined oldest first with a blank line between. */
export function joinedDictationText(entries: DictationEntry[]) {
  return entries
    .map((entry) => (entry.finalText || entry.rawText).trim())
    .filter(Boolean)
    .reverse()
    .join("\n\n");
}
