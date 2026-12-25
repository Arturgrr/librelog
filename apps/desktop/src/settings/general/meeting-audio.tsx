import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";

import { commands as dictation } from "@anlg/plugin-dictation";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { dictationAudioBehaviors } from "~/dictation/environment";
import { OwnVoiceSetting } from "~/settings/own-voice";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { SettingToggle } from "~/settings/toggle";
import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValue } from "~/shared/config";
import { usePermission } from "~/shared/hooks/usePermissions";
import {
  ALL_AUDIO,
  MeetingAudioSourceItems,
  useMeetingAudioSources,
} from "~/stt/meeting-audio-source";

export function PauseMediaSetting() {
  const os = platform();
  const canPause = dictationAudioBehaviors({
    os,
    appStore: isAppStoreBuild(),
  }).includes("pause");
  const pauseMedia = useConfigValue("meeting_pause_media");
  const setPauseMedia = useSetSettingValue("meeting_pause_media");
  // macOS asks once per player whether Librelog may pause it; a meeting
  // starting must not wait on that prompt, so it is asked here.
  const playerAccess = useMutation({
    mutationFn: async () => {
      const result = await dictation.requestMediaControl();
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
  });
  if (!canPause) return null;
  return (
    <SettingSwitchRow
      id="meeting-pause-media"
      title={<Trans>Pause media while recording</Trans>}
      description={
        os === "macos" ? (
          <Trans>
            Pauses Music, Spotify, and VLC when a meeting starts recording, and
            resumes them when it stops.
          </Trans>
        ) : (
          <Trans>
            Pauses apps and browser tabs that are playing when a meeting starts
            recording, and resumes them when it stops.
          </Trans>
        )
      }
      checked={pauseMedia}
      onChange={(value) => {
        setPauseMedia(value);
        if (value && os === "macos") playerAccess.mutate();
      }}
    />
  );
}

export function ExcludeDictationSetting() {
  return (
    <SettingToggle
      setting="meeting_exclude_dictation"
      id="meeting-exclude-dictation"
      title={<Trans>Leave dictation out of the meeting</Trans>}
      description={
        <Trans>
          While you dictate into another app, your microphone is left out of the
          meeting recording. The call audio keeps recording.
        </Trans>
      }
    />
  );
}

export function NoiseCleanupSetting() {
  return (
    <SettingToggle
      setting="meeting_noise_cleanup"
      id="meeting-noise-cleanup"
      title={<Trans>Reduce noise before transcribing</Trans>}
      description={
        <Trans>
          Cuts steady noise, such as a fan or an air conditioner, from what the
          transcription hears. The recording keeps the original sound. Leave it
          off in a quiet room, where it can take away quiet words.
        </Trans>
      }
    />
  );
}

export function MeetingOwnVoiceSetting() {
  return (
    <OwnVoiceSetting
      setting="meeting_own_voice_only"
      id="meeting-own-voice-only"
      title={<Trans>Keep only my voice on the microphone (experimental)</Trans>}
      description={
        <Trans>
          Leaves people talking near you out of the transcript. The recording
          keeps them. Leave it off when several people share your microphone.
        </Trans>
      }
    />
  );
}

export function SpeakerNamesSetting() {
  return (
    <SettingToggle
      setting="meeting_speaker_names"
      id="meeting-speaker-names"
      title={<Trans>Name speakers from the call app</Trans>}
      description={
        platform() === "macos" ? (
          <Trans>
            While a meeting records, reads in the Slack, Google Meet, or Zoom
            window who is speaking and puts their name on what they say. Needs
            the Accessibility permission. Names you set yourself always stay.
          </Trans>
        ) : (
          <Trans>
            While a meeting records, reads in the Slack, Google Meet, or Zoom
            window who is speaking and puts their name on what they say. Names
            you set yourself always stay.
          </Trans>
        )
      }
    />
  );
}

export function MeetingAudioSourceSetting() {
  const source = useConfigValue("meeting_audio_source");
  const setSource = useSetSettingValue("meeting_audio_source");
  const sources = useMeetingAudioSources();

  return (
    <SettingRow
      id="meeting-audio-source"
      title={<Trans>Meeting audio</Trans>}
      description={
        <Trans>
          What a meeting records from your computer besides your microphone.
          Pick one app or output to leave music and other sounds out. An app
          must be playing to be listed. You can also pick it for one meeting,
          next to Record.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select
          value={source || ALL_AUDIO}
          onValueChange={(value) => setSource(value === ALL_AUDIO ? "" : value)}
          onOpenChange={(open) => {
            if (open) void sources.refetch();
          }}
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <MeetingAudioSourceItems sources={sources.data} selected={source} />
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

export function SystemAudioCaptureSetting() {
  const { t } = useLingui();
  const backend = useConfigValue("macos_system_audio");
  const setBackend = useSetSettingValue("macos_system_audio");

  return (
    <>
      <SettingRow
        id="macos-system-audio"
        title={<Trans>System audio capture</Trans>}
        description={
          <Trans>
            How Librelog hears your Mac. If meetings come out without the other
            side's audio, try ScreenCaptureKit. It needs the Screen Recording
            permission, and one output device is always recorded through Core
            Audio.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select value={backend} onValueChange={setBackend}>
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="core-audio">{t`Core Audio`}</SelectItem>
              <SelectItem value="screen-capture-kit">
                ScreenCaptureKit
              </SelectItem>
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      {backend === "screen-capture-kit" && <ScreenRecordingNotice />}
    </>
  );
}

function ScreenRecordingNotice() {
  const permission = usePermission("screenRecording");
  if (!permission.status || permission.status === "authorized") return null;
  return (
    <div className="flex items-center justify-between gap-4">
      <p className="text-muted-foreground text-xs">
        <Trans>
          Until you allow Screen Recording, meetings keep using Core Audio.
        </Trans>
      </p>
      <Button
        type="button"
        size="sm"
        variant="outline"
        disabled={permission.isPending}
        onClick={permission.request}
      >
        <Trans>Allow</Trans>
      </Button>
    </div>
  );
}
