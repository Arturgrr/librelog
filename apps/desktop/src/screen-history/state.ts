import { create } from "zustand";

import type { HistoryStatus } from "@anlg/plugin-screen-history";

/** What the replay and the screen memory are doing, as the plugin tells it. */
export const useScreenHistoryStatus = create<{
  status: HistoryStatus | null;
  /** The shortcuts could not be registered. */
  shortcutError: string | null;
}>(() => ({ status: null, shortcutError: null }));

/** Whether it is running, also while it holds back for now. */
export const runs = (phase: string | undefined) =>
  phase === "on" || phase === "held";
