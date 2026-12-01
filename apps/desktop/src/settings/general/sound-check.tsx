import { Trans } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import {
  commands as transcriptionCommands,
  type MicrophoneCheck,
  type SoundOutputCheck,
} from "@anlg/plugin-transcription";
import { Check, Warning } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { SettingRow } from "~/settings/setting-row";
import { useListener } from "~/stt/contexts";
import { useMicrophoneDevice } from "~/stt/microphone-priority";

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/**
 * Checks, before a call, that the microphone hears you, that the
 * computer's audio is captured, and whether the microphone hears the
 * speakers.
 */
export function SoundCheckSetting() {
  const device = useMicrophoneDevice();
  const meetingActive = useListener(
    (state) => state.live.status !== "inactive" || state.live.loading,
  );
  const [phase, setPhase] = useState<"speak" | "tone" | null>(null);
  const check = useMutation({
    mutationFn: async (): Promise<{
      microphone: MicrophoneCheck;
      output: SoundOutputCheck;
    }> => {
      setPhase("speak");
      const microphone = unwrap(
        await transcriptionCommands.checkMicrophone(device || null),
      );
      setPhase("tone");
      const output = unwrap(
        await transcriptionCommands.checkSoundOutput(device || null),
      );
      return { microphone, output };
    },
    onSettled: () => setPhase(null),
  });

  return (
    <div className="flex flex-col gap-2">
      <SettingRow
        id="sound-check"
        title={<Trans>Sound check</Trans>}
        description={
          <Trans>
            Before a call, check that your microphone hears you, that Librelog
            records your computer's audio, and whether your microphone picks up
            your speakers.
          </Trans>
        }
        controlWidth="content"
      >
        {() => (
          <Button
            type="button"
            variant="outline"
            disabled={meetingActive || check.isPending}
            onClick={() => check.mutate()}
          >
            {check.isPending ? (
              <Trans>Checking…</Trans>
            ) : (
              <Trans>Check sound</Trans>
            )}
          </Button>
        )}
      </SettingRow>
      {meetingActive ? (
        <p className="text-muted-foreground text-xs">
          <Trans>The sound check runs once your meeting ends.</Trans>
        </p>
      ) : phase === "speak" ? (
        <p className="text-sm" role="status">
          <Trans>Say a few words into your microphone…</Trans>
        </p>
      ) : phase === "tone" ? (
        <p className="text-sm" role="status">
          <Trans>Stay quiet: Librelog plays a short tone.</Trans>
        </p>
      ) : check.error ? (
        <p role="alert" className="text-destructive text-sm">
          <Trans>The sound check couldn't open your microphone.</Trans>
        </p>
      ) : check.data ? (
        <SoundCheckResults {...check.data} />
      ) : null}
    </div>
  );
}

function SoundCheckResults({
  microphone,
  output,
}: {
  microphone: MicrophoneCheck;
  output: SoundOutputCheck;
}) {
  return (
    <ul className="flex flex-col gap-1.5 text-sm">
      <Result ok={microphone.heard}>
        {microphone.heard ? (
          <Trans>Your microphone hears you.</Trans>
        ) : (
          <Trans>
            Your microphone barely heard you. Check that it isn't muted or
            turned down, or choose another one.
          </Trans>
        )}
      </Result>
      <Result ok={output.systemAudio === "heard"}>
        {output.systemAudio === "heard" ? (
          <Trans>
            Librelog hears your computer's audio, so the other side of a call is
            recorded.
          </Trans>
        ) : output.systemAudio === "silent" ? (
          <Trans>
            Librelog played a tone but didn't hear it in your computer's audio.
            Check that sound isn't muted and plays through your current output
            device, and on a Mac that Librelog may record system audio.
          </Trans>
        ) : (
          <Trans>
            Librelog can't record your computer's audio, so the other side of a
            call would be missing. On a Mac, allow it in Privacy & Security.
          </Trans>
        )}
      </Result>
      {output.microphoneAvailable && (
        <Result ok={!output.echo}>
          {output.echo ? (
            <Trans>
              Your microphone hears your speakers. Use headphones so the other
              side's voices stay off your microphone; Librelog removes the echo
              it can.
            </Trans>
          ) : (
            <Trans>No echo: your microphone doesn't hear your speakers.</Trans>
          )}
        </Result>
      )}
    </ul>
  );
}

function Result({ ok, children }: { ok: boolean; children: React.ReactNode }) {
  return (
    <li className="flex items-start gap-2">
      {ok ? (
        <Check className="text-muted-foreground mt-0.5 size-4 shrink-0" />
      ) : (
        <Warning className="text-danger mt-0.5 size-4 shrink-0" />
      )}
      <span>{children}</span>
    </li>
  );
}
