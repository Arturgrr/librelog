import { commands as transcription } from "@anlg/plugin-transcription";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useConfigValue } from "~/shared/config";

/**
 * Hands the chosen meeting audio source to the capture, which reads it when
 * a recording starts. A change applies it again.
 */
export function MeetingAudioSourceSync() {
  const source = useConfigValue("meeting_audio_source");
  return <ApplyMeetingAudioSource key={source} source={source} />;
}

function ApplyMeetingAudioSource({ source }: { source: string }) {
  useMountEffect(() => {
    void transcription.setMeetingAudioSource(source).catch(console.error);
  });
  return null;
}
