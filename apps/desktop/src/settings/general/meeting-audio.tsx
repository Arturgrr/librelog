import { Trans } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";

import { commands as dictation } from "@anlg/plugin-dictation";

import { dictationAudioBehaviors } from "~/dictation/environment";
import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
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
    </>
  );
}
