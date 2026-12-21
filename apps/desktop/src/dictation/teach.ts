import { create } from "zustand";

import { MAX_DICTIONARY_TERM_LENGTH } from "~/stt/keywords";

// A taught spelling longer than this is a sentence, not the term said.
const MAX_TAUGHT_WORDS = 6;

/**
 * Teaching a Dictionary term how you say it: the next dictation records you
 * saying the term, and what your speech model writes for it becomes one of
 * its misheard spellings, so it is written as the term from then on. Works
 * with any model, since it learns what the model hears rather than the sound.
 */
export const useTeachPronunciation = create<{
  /** The term the next dictation says; null when not teaching. */
  teaching: string | null;
  /** What the model heard for a term, until the Dictionary takes it. */
  heard: { term: string; text: string } | null;
}>(() => ({ teaching: null, heard: null }));

export function startTeaching(term: string) {
  useTeachPronunciation.setState({ teaching: term, heard: null });
}

export function stopTeaching() {
  useTeachPronunciation.setState({ teaching: null });
}

/**
 * Takes the dictation `text` as the term being taught, if one is; returns
 * whether it did, so the dictation is not typed.
 */
export function takeTaughtDictation(text: string): boolean {
  const { teaching } = useTeachPronunciation.getState();
  if (!teaching) return false;
  useTeachPronunciation.setState({
    teaching: null,
    heard: { term: teaching, text },
  });
  return true;
}

/**
 * The spelling the model wrote for `term`, to keep as misheard, or null when
 * there is none to learn: nothing heard, the term itself, or a sentence.
 */
export function taughtSpelling(term: string, heard: string): string | null {
  const spelling = heard
    .trim()
    .replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "");
  if (!spelling) return null;
  if (spelling.toLocaleLowerCase() === term.trim().toLocaleLowerCase())
    return null;
  if (spelling.split(/\s+/u).length > MAX_TAUGHT_WORDS) return null;
  if ([...spelling].length > MAX_DICTIONARY_TERM_LENGTH) return null;
  return spelling;
}
