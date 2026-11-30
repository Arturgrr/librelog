import { create } from "zustand";

import { MAX_DICTIONARY_TERM_LENGTH } from "~/stt/keywords";

/** A term another surface asks the Dictionary's add field to show and focus. */
export const useDictionaryDraft = create<{
  draft: { term: string; id: number } | null;
}>(() => ({ draft: null }));

let drafts = 0;

export function requestDictionaryDraft(term: string) {
  drafts += 1;
  useDictionaryDraft.setState({ draft: { term, id: drafts } });
}

export function takeDictionaryDraft(id: number) {
  const { draft } = useDictionaryDraft.getState();
  if (draft?.id === id) useDictionaryDraft.setState({ draft: null });
}

/** Selected text worth offering as a term: one short line, or nothing. */
export function draftTermFromSelection(selection: string | null | undefined) {
  const text = (selection ?? "").trim();
  if (/[\n\r]/.test(text)) return "";
  const term = text.replace(/\s+/g, " ");
  return [...term].length <= MAX_DICTIONARY_TERM_LENGTH ? term : "";
}
