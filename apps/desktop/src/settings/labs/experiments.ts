import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";

import type { SETTING_DEFINITIONS, SettingKey } from "~/settings/schema";
import type { SettingId } from "~/settings/search-index";
import type { SettingsPlace } from "~/store/zustand/tabs";

type SwitchKey = {
  [K in SettingKey]: (typeof SETTING_DEFINITIONS)[K]["type"] extends "boolean"
    ? K
    : never;
}[SettingKey];

export type LabGroup = "dictation" | "meetings" | "screen" | "models";

export type Experiment = {
  /** The switch that turns it on, the same one as where the feature lives. */
  setting: SwitchKey;
  /** Switches it can't work without, turned on with it. */
  needs?: SwitchKey[];
  group: LabGroup;
  title: MessageDescriptor;
  description: MessageDescriptor;
  /** Where the rest of its settings are: a row, or a page without one. */
  row?: SettingId;
  page?: SettingsPlace;
  /** Every platform when left out. */
  platforms?: string[];
  /** Works only once the app knows the person's voice. */
  ownVoice?: "own-voice-only" | "meeting-own-voice-only";
};

/**
 * Every feature still being tried out, all off until turned on. A feature that
 * leaves the list keeps its setting where it lives.
 */
export const EXPERIMENTS: Experiment[] = [
  {
    setting: "dictation_live_typing",
    needs: ["dictation_live_preview"],
    group: "dictation",
    title: msg`Type live into the field`,
    description: msg`Shows the words underlined in the field while you speak, then the finished text. Turns on the live preview too.`,
    row: "live-typing",
    platforms: ["linux"],
  },
  {
    setting: "dictation_live_typing_canvas",
    needs: ["dictation_live_preview"],
    group: "dictation",
    title: msg`Type live into web documents`,
    description: msg`In Google Docs, Word on the web, Zoho Writer and ONLYOFFICE, types the words while you speak and corrects them at the end. Turns on the live preview too.`,
    row: "live-typing-canvas",
    platforms: ["macos"],
  },
  {
    setting: "dictation_own_voice_only",
    group: "dictation",
    title: msg`Keep only my voice in dictation`,
    description: msg`Silences stretches where someone else talks near you.`,
    row: "own-voice-only",
    ownVoice: "own-voice-only",
  },
  {
    setting: "dictation_answer_panel",
    group: "dictation",
    title: msg`Answer questions in a panel`,
    description: msg`Ask your assistant by name, from any app, and read the answer in a floating panel. Give the assistant a name first.`,
    row: "answer-panel",
  },
  {
    setting: "dictation_spoken_disfluencies",
    group: "dictation",
    title: msg`Clean up what I say`,
    description: msg`Drops repeated and corrected words without AI, in English and Portuguese.`,
    row: "spoken-disfluencies",
  },
  {
    setting: "autocomplete_enabled",
    group: "dictation",
    title: msg`Autocomplete`,
    description: msg`Suggests how your sentence goes on while you type in any app, with a model on this computer.`,
    row: "autocomplete",
  },
  {
    setting: "voice_filter_enabled",
    group: "dictation",
    title: msg`Voice filter for calls`,
    description: msg`Changes what people in a call hear of you while you dictate.`,
    row: "voice-filter",
  },
  {
    setting: "meeting_live_diarization",
    group: "meetings",
    title: msg`Separate voices live`,
    description: msg`Tells people apart while an on-device model transcribes the meeting.`,
    row: "meeting-live-diarization",
    platforms: ["macos"],
  },
  {
    setting: "meeting_own_voice_only",
    group: "meetings",
    title: msg`Keep only my voice in meetings`,
    description: msg`Leaves people talking near your microphone out of the transcript.`,
    row: "meeting-own-voice-only",
    ownVoice: "meeting-own-voice-only",
  },
  {
    setting: "meeting_screen_video",
    group: "meetings",
    title: msg`Record the screen in meetings`,
    description: msg`Keeps a video of your screen in the note, in step with the recording. Takes a lot of disk space.`,
    row: "meeting-screen-video",
    platforms: ["macos", "linux"],
  },
  {
    setting: "screen_memory_enabled",
    group: "screen",
    title: msg`Remember what was on screen`,
    description: msg`Takes a picture of the window in front every 10 seconds, so you can search it later. It stays on this computer.`,
    row: "enable-screen-memory",
  },
  {
    setting: "local_llm_speculative",
    group: "models",
    title: msg`Faster answers with speculative decoding`,
    description: msg`Makes the built-in model quicker when it repeats its source, as cleanup and summaries do.`,
    page: { tab: "intelligence" },
  },
];

export function availableExperiments(
  os: string,
  can: { screenMemory: boolean },
): Experiment[] {
  return EXPERIMENTS.filter(
    ({ setting, platforms }) =>
      (!platforms || platforms.includes(os)) &&
      (setting !== "screen_memory_enabled" || can.screenMemory),
  );
}
