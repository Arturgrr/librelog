import { create } from "zustand";

import type { ChannelLanguages } from "@anlg/plugin-transcription";

/**
 * Languages picked for the meeting being recorded, overriding Settings until
 * it stops. `mine` is what you speak; `theirs` what the other side of the
 * call speaks, when that differs. Empty strings mean "as in Settings".
 */
export type LiveLanguageChoice = {
  sessionId: string;
  mine: string;
  theirs: string;
};

type LiveLanguageState = {
  choice: LiveLanguageChoice | null;
  setChoice: (choice: LiveLanguageChoice | null) => void;
};

export const useLiveLanguage = create<LiveLanguageState>((set) => ({
  choice: null,
  setChoice: (choice) => set({ choice }),
}));

/**
 * The languages to stream with: every language either side speaks, and
 * which side speaks which when they differ, so engines that open one stream
 * per side can listen for the right one on each.
 */
export function resolveLiveLanguages(
  settingsLanguages: readonly string[],
  choice: Pick<LiveLanguageChoice, "mine" | "theirs"> | null,
): { languages: string[]; channel_languages: ChannelLanguages | null } {
  const mine = choice?.mine ? [choice.mine] : [...settingsLanguages];
  const theirs = choice?.theirs ? [choice.theirs] : mine;
  const languages = [...new Set([...mine, ...theirs])];
  const sameSides =
    mine.length === theirs.length &&
    mine.every((language) => theirs.includes(language));
  return {
    languages,
    channel_languages: sameSides ? null : { mic: mine, remote: theirs },
  };
}
