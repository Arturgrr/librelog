import { useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";

import { commands as transcription } from "@anlg/plugin-transcription";
import {
  SelectGroup,
  SelectItem,
  SelectLabel,
} from "@anlg/ui/components/ui/select";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useConfigValue } from "~/shared/config";
import { useListener } from "~/stt/contexts";
import {
  resolveMeetingAudioSource,
  useMeetingAudio,
} from "~/stt/meeting-audio-status";

export const ALL_AUDIO = "all";

/**
 * Hands the meeting audio source and the macOS capture method to the
 * capture. A running recording moves to a new choice at once.
 */
export function MeetingAudioSourceSync() {
  const setting = useConfigValue("meeting_audio_source");
  const backend = useConfigValue("macos_system_audio");
  const choice = useMeetingAudio((state) => state.choice);
  const recording = useListener((state) => state.live.sessionId);
  const source = resolveMeetingAudioSource(setting, choice, recording);
  return (
    <>
      <Apply key={`source:${source}`} apply={() => applySource(source)} />
      <Apply key={`backend:${backend}`} apply={() => applyBackend(backend)} />
    </>
  );
}

const applySource = (source: string) =>
  transcription.setMeetingAudioSource(source);
const applyBackend = (backend: string) =>
  transcription.setSystemAudioBackend(backend);

function Apply({ apply }: { apply: () => Promise<unknown> }) {
  useMountEffect(() => {
    void apply().catch(console.error);
  });
  return null;
}

export function useMeetingAudioSources() {
  return useQuery({
    queryKey: ["meeting-audio-sources"],
    queryFn: async () => {
      const result = await transcription.listMeetingAudioSources();
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
  });
}

/** The choices for a select of the meeting's audio source. */
export function MeetingAudioSourceItems({
  sources,
  selected,
}: {
  sources: ReturnType<typeof useMeetingAudioSources>["data"];
  selected: string;
}) {
  const { t } = useLingui();
  const options = sources ?? [];
  const devices = options.filter((option) => option.kind === "device");
  const apps = options.filter((option) => option.kind === "app");
  // A chosen app that is not playing right now is still the choice.
  const savedMissing =
    selected && !options.some((option) => option.value === selected);
  return (
    <>
      <SelectItem value={ALL_AUDIO}>{t`All computer audio`}</SelectItem>
      {savedMissing && (
        <SelectItem value={selected}>
          {selected.replace(/^(device|app):/, "")}
        </SelectItem>
      )}
      {devices.length > 0 && (
        <SelectGroup>
          <SelectLabel>{t`Outputs`}</SelectLabel>
          {devices.map((option) => (
            <SelectItem key={option.value} value={option.value}>
              {option.name}
            </SelectItem>
          ))}
        </SelectGroup>
      )}
      {apps.length > 0 && (
        <SelectGroup>
          <SelectLabel>{t`Apps`}</SelectLabel>
          {apps.map((option) => (
            <SelectItem key={option.value} value={option.value}>
              {option.name}
            </SelectItem>
          ))}
        </SelectGroup>
      )}
    </>
  );
}
