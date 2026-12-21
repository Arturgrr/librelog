import { commands as dictation } from "@anlg/plugin-dictation";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useConfigValue } from "~/shared/config";

/**
 * The stored choice of input per multi-channel microphone, by device name,
 * counted from 1. Anything that is not a whole input number is dropped, so
 * a hand-edited or older value never reaches the recorder.
 */
export function parseInputChannels(json: string): Record<string, number> {
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return {};
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
  return Object.fromEntries(
    Object.entries(parsed).filter(
      (entry): entry is [string, number] =>
        Number.isInteger(entry[1]) && entry[1] >= 1 && entry[1] <= 0xffff,
    ),
  );
}

/** Hands the recorder which input each audio interface records; a change applies it again. */
export function InputChannels() {
  const channels = useConfigValue("microphone_input_channels");
  return <ApplyInputChannels key={channels} channels={channels} />;
}

function ApplyInputChannels({ channels }: { channels: string }) {
  useMountEffect(() => {
    void (async () => {
      const result = await dictation.setInputChannels(
        parseInputChannels(channels),
      );
      if (result.status === "error") console.error(result.error);
    })().catch(console.error);
  });
  return null;
}
