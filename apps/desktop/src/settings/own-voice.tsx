import { Trans } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";

import { commands as transcription } from "@anlg/plugin-transcription";
import { Button } from "@anlg/ui/components/ui/button";

import { KNOWN_VOICES_QUERY } from "~/settings/general/known-voices";
import { openSettingsPage, revealSetting } from "~/settings/links";
import { useSetSettingValue } from "~/settings/queries";
import { SettingRow, SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { useLocalUserId } from "~/shared/owner-user";

/** Whether meetings taught Librelog the person's voiceprint. */
export function useKnowsMyVoice(): boolean {
  const userId = useLocalUserId();
  const { data: voices } = useQuery(KNOWN_VOICES_QUERY);
  return voices?.people.some((person) => person.humanId === userId) ?? false;
}

/**
 * "Keep only my voice", for dictation or for meetings. It needs your
 * voiceprint, which meetings learn, so without one the row says how to get it.
 */
export function OwnVoiceSetting({
  setting,
  id,
  title,
  description,
}: {
  setting: "dictation_own_voice_only" | "meeting_own_voice_only";
  id: "own-voice-only" | "meeting-own-voice-only";
  title: ReactNode;
  description: ReactNode;
}) {
  const userId = useLocalUserId();
  const enabled = useConfigValue(setting);
  const setEnabled = useSetSettingValue(setting);
  const { data: voices } = useQuery(KNOWN_VOICES_QUERY);
  if (!voices || !userId) return null;

  if (!voices.people.some((person) => person.humanId === userId)) {
    return (
      <SettingRow
        id={id}
        title={title}
        description={
          <Trans>
            Librelog doesn't know your voice yet. Turn on Remember speakers,
            then record a meeting with headphones on, or name yourself in a
            transcript.
          </Trans>
        }
        controlWidth="content"
      >
        {(labelProps) => (
          <Button
            {...labelProps}
            type="button"
            size="sm"
            variant="outline"
            onClick={() => {
              openSettingsPage("notes", "voices");
              revealSetting("remember-speakers");
            }}
          >
            <Trans>Open voices</Trans>
          </Button>
        )}
      </SettingRow>
    );
  }
  return (
    <>
      <SettingSwitchRow
        id={id}
        title={title}
        description={description}
        checked={enabled}
        onChange={setEnabled}
      />
      {enabled && <OwnVoicePreview userId={userId} />}
    </>
  );
}

function OwnVoicePreview({ userId }: { userId: string }) {
  const microphone = useConfigValue("microphone_device");
  const preview = useMutation({
    mutationFn: async () => {
      const result = await transcription.previewOwnVoice(
        userId,
        microphone || null,
      );
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
  });
  const seconds = Math.round(preview.data?.silencedSeconds ?? 0);
  return (
    <SettingRow
      title={<Trans>Try it</Trans>}
      description={
        <span role="status">
          {preview.isPending ? (
            <Trans>
              Speak for four seconds, then let someone else speak for four. You
              hear the recording first, then what is kept.
            </Trans>
          ) : preview.isError ? (
            preview.error.message
          ) : !preview.data ? (
            <Trans>
              Records eight seconds and plays them before and after.
            </Trans>
          ) : !preview.data.recognized ? (
            <Trans>
              Your voice wasn't recognized, so nothing was cut. Try closer to
              the microphone, or let more meetings learn your voice.
            </Trans>
          ) : seconds === 0 ? (
            <Trans>Your voice was recognized and nothing was cut.</Trans>
          ) : (
            <Trans>
              Your voice was recognized. About {seconds} s of other sound was
              cut.
            </Trans>
          )}
        </span>
      }
      controlWidth="content"
    >
      {(labelProps) => (
        <Button
          {...labelProps}
          type="button"
          size="sm"
          variant="outline"
          disabled={preview.isPending}
          onClick={() => preview.mutate()}
        >
          <Trans>Preview</Trans>
        </Button>
      )}
    </SettingRow>
  );
}
