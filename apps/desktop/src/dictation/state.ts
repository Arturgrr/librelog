import { create } from "zustand";

import type { StopPhrase } from "@anlg/plugin-dictation";

import type { DictationPhase } from "./controller";

/** How a dictation started to print its text ended. */
export type PrintResult =
  | { type: "printed"; text: string; rawText: string }
  | { type: "failed"; code: string; message: string };

/**
 * A dictation started from the CLI whose text goes back to it instead of
 * being typed or copied. `settle` is called once, however it ends.
 */
export type DictationPrint = { settle: (result: PrintResult) => void };

export type DictationCommand = "start" | "stop" | "toggle" | "cancel";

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
  /** The last dictation's words as heard, before cleanup. */
  lastHeard: string;
  ready: boolean;
  retry: number;
  /** Cancels the capture in progress and every pending dictation. */
  cancel: (() => void) | null;
  /**
   * What the CLI drives, as the shortcut would; `run` resolves whether the
   * command changed anything, once `phase` and `capturing` show it. Null
   * while dictation is off.
   */
  control: {
    run: (
      command: DictationCommand,
      print?: DictationPrint,
      /** The microphone this one dictation records from, by name. */
      microphone?: string | null,
    ) => Promise<boolean>;
    /** The wake word's listener heard `phrase` end the dictation recording. */
    stopHeard: (phrase: StopPhrase) => void;
    /** Cancels `print`'s capture if it is still recording. */
    abandon: (print: DictationPrint) => void;
  } | null;
}>(() => ({
  capturingShortcut: false,
  shortcutsPaused: false,
  phase: "idle",
  capturing: false,
  pending: 0,
  error: null,
  lastTranscript: "",
  lastHeard: "",
  ready: false,
  retry: 0,
  cancel: null,
  control: null,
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
