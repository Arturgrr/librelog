import { useEffect } from "react";

import { commands as transcriptionCommands } from "@anlg/plugin-transcription";

import { useConfigValue } from "~/shared/config";

const DAYS = {
  oneWeek: 7,
  oneMonth: 30,
  threeMonths: 90,
  oneYear: 365,
} as const;

export const TRANSCRIPT_RETENTION_OPTIONS = [
  "oneWeek",
  "oneMonth",
  "threeMonths",
  "oneYear",
  "forever",
] as const;

const SWEEP_INTERVAL_MS = 6 * 60 * 60 * 1000;

export function transcriptRetentionDays(value: unknown): number | null {
  return typeof value === "string" && value in DAYS
    ? DAYS[value as keyof typeof DAYS]
    : null;
}

/**
 * Deletes the transcripts of meetings older than the chosen retention, at
 * start and every few hours while the app is open.
 */
export function TranscriptRetention() {
  const days = transcriptRetentionDays(useConfigValue("transcript_retention"));

  useEffect(() => {
    if (days === null) return;
    const sweep = () =>
      void transcriptionCommands
        .expireSessionTranscripts(days)
        .then((result) => {
          if (result.status === "error") throw new Error(result.error);
        })
        .catch((error) =>
          console.error("[transcript-retention] sweep failed", error),
        );
    sweep();
    const timer = setInterval(sweep, SWEEP_INTERVAL_MS);
    return () => clearInterval(timer);
  }, [days]);

  return null;
}
