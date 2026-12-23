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
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValue } from "~/shared/config";
import { usePermission } from "~/shared/hooks/usePermissions";
import {
  ALL_AUDIO,
  MeetingAudioSourceItems,
  useMeetingAudioSources,
} from "~/stt/meeting-audio-source";

export function MeetingAudioSettings() {
  const os = platform();
  const appStore = isAppStoreBuild();
  const canPause = dictationAudioBehaviors({ os, appStore }).includes("pause");
  const pauseMedia = useConfigValue("meeting_pause_media");
  const setPauseMedia = useSetSettingValue("meeting_pause_media");
  const excludeDictation = useConfigValue("meeting_exclude_dictation");
  const setExcludeDictation = useSetSettingValue("meeting_exclude_dictation");
  const speakerNames = useConfigValue("meeting_speaker_names");
  const setSpeakerNames = useSetSettingValue("meeting_speaker_names");
  const liveDiarization = useConfigValue("meeting_live_diarization");
  const setLiveDiarization = useSetSettingValue("meeting_live_diarization");
  // macOS asks once per player whether Librelog may pause it; a meeting
  // starting must not wait on that prompt, so it is asked here.
  const playerAccess = useMutation({
    mutationFn: async () => {
      const result = await dictation.requestMediaControl();
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
  });

  return (
    <>
      {canPause && (
        <SettingSwitchRow
          id="meeting-pause-media"
          title={<Trans>Pause media while recording</Trans>}
          description={
            os === "macos" ? (
              <Trans>
                Pauses Music, Spotify, and VLC when a meeting starts recording,
                and resumes them when it stops.
              </Trans>
            ) : (
              <Trans>
                Pauses apps and browser tabs that are playing when a meeting
                starts recording, and resumes them when it stops.
              </Trans>
            )
          }
          checked={pauseMedia}
          onChange={(value) => {
            setPauseMedia(value);
            if (value && os === "macos") playerAccess.mutate();
          }}
        />
      )}
      <SettingSwitchRow
        id="meeting-exclude-dictation"
        title={<Trans>Leave dictation out of the meeting</Trans>}
        description={
          <Trans>
            While you dictate into another app, your microphone is left out of
            the meeting recording. The call audio keeps recording.
          </Trans>
        }
        checked={excludeDictation}
        onChange={setExcludeDictation}
      />
      <MeetingAudioSourceSetting />
      {os === "macos" && <SystemAudioCaptureSetting />}
      <SettingSwitchRow
        id="meeting-speaker-names"
        title={<Trans>Name speakers from the call app</Trans>}
        description={
          os === "macos" ? (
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
        checked={speakerNames}
        onChange={setSpeakerNames}
      />
      <SettingSwitchRow
        id="meeting-live-diarization"
        title={<Trans>Separate voices live (experimental)</Trans>}
        description={
          <Trans>
            While a meeting records with an on-device model, tell the people in
            the call apart as they speak, without knowing how many there are.
            Uses more of your computer while recording.
          </Trans>
        }
        checked={liveDiarization}
        onChange={setLiveDiarization}
      />
    </>
  );
}

function MeetingAudioSourceSetting() {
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

function SystemAudioCaptureSetting() {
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
