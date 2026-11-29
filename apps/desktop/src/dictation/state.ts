import { create } from "zustand";

import type { DictationPhase } from "./controller";

export const useDictationStatus = create<{
  capturingShortcut: boolean;
  /** Every Librelog shortcut is paused from the tray until resumed. */
  shortcutsPaused: boolean;
  /** A capture's phase while one is in progress, else `transcribing` while jobs are pending. */
  phase: DictationPhase;
  /** A capture is starting or recording. */
  capturing: boolean;
  /** Accepted dictations not yet finished. */
  pending: number;
  error: string | null;
  lastTranscript: string;
  ready: boolean;
  retry: number;
  /** Cancels the capture in progress and every pending dictation. */
  cancel: (() => void) | null;
}>(() => ({
  capturingShortcut: false,
  shortcutsPaused: false,
  phase: "idle",
  capturing: false,
  pending: 0,
  error: null,
  lastTranscript: "",
  ready: false,
  retry: 0,
  cancel: null,
}));

/**
 * The global shortcuts are released while Settings records one, and while
 * they are paused, so the keys reach other apps.
 */
export function shortcutsReleased(state: {
  capturingShortcut: boolean;
  shortcutsPaused: boolean;
}) {
  return state.capturingShortcut || state.shortcutsPaused;
}
