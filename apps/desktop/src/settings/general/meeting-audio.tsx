import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";

import { commands as dictation } from "@anlg/plugin-dictation";
import { commands as transcription } from "@anlg/plugin-transcription";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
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

export function MeetingAudioSettings() {
  const os = platform();
  const appStore = isAppStoreBuild();
  const canPause = dictationAudioBehaviors({ os, appStore }).includes("pause");
  const pauseMedia = useConfigValue("meeting_pause_media");
  const setPauseMedia = useSetSettingValue("meeting_pause_media");
  const excludeDictation = useConfigValue("meeting_exclude_dictation");
  const setExcludeDictation = useSetSettingValue("meeting_exclude_dictation");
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

const ALL_AUDIO = "all";

function MeetingAudioSourceSetting() {
  const { t } = useLingui();
  const source = useConfigValue("meeting_audio_source");
  const setSource = useSetSettingValue("meeting_audio_source");
  const sources = useQuery({
    queryKey: ["meeting-audio-sources"],
    queryFn: async () => {
      const result = await transcription.listMeetingAudioSources();
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
  });
  const options = sources.data ?? [];
  // Where the platform offers no choice (macOS), everything is recorded.
  if (options.length === 0 && !source) return null;

  const devices = options.filter((option) => option.kind === "device");
  const apps = options.filter((option) => option.kind === "app");
  // A chosen app that is not playing right now is still the choice.
  const savedMissing =
    source && !options.some((option) => option.value === source);

  return (
    <SettingRow
      id="meeting-audio-source"
      title={<Trans>Meeting audio</Trans>}
      description={
        <Trans>
          What a meeting records from your computer besides your microphone.
          Pick one app or output to leave music and other sounds out. An app
          must be playing to be listed.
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
            <SelectItem value={ALL_AUDIO}>{t`All computer audio`}</SelectItem>
            {savedMissing && (
              <SelectItem value={source}>
                {source.replace(/^(device|app):/, "")}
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
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}
