import { Trans } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import {
  AutoRecordAppsSetting,
  ForgotToRecordSetting,
} from "./auto-record-apps";
import { ScreenDescriptionsSetting } from "./screen-descriptions";

import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

interface SettingItem {
  value: boolean;
  onChange: (value: boolean) => void;
}

export function MeetingSettingsView({
  autoStopMeetings,
  floatingBar,
  meetingDisclosureAutoPost,
  captureMeetingChat,
  captureSharedScreens,
  liveChapters,
  autoSummary,
}: {
  autoStopMeetings: SettingItem;
  floatingBar: SettingItem;
  meetingDisclosureAutoPost: SettingItem;
  captureMeetingChat: SettingItem;
  captureSharedScreens: SettingItem;
  liveChapters: SettingItem;
  autoSummary: SettingItem;
}) {
  const currentPlatform = platform();
  const supportsMeetingAx =
    currentPlatform === "macos" || currentPlatform === "linux";
  // On Windows only the browser extension reaches the call's chat.
  const viaExtension =
    useConfigValue("browser_extension_enabled") && !supportsMeetingAx;
  // Where Capture records the screen.
  const supportsScreenRecording =
    currentPlatform === "macos" || currentPlatform === "linux";

  return (
    <div className="flex flex-col gap-4">
      <AutoRecordAppsSetting />
      <ForgotToRecordSetting />
      <SettingSwitchRow
        id="stop-when-meeting-ends"
        title={<Trans>Stop when meeting ends</Trans>}
        description={
          <Trans>
            Stop listening when your call ends. Recordings you started yourself
            ask first.
          </Trans>
        }
        checked={autoStopMeetings.value}
        onChange={autoStopMeetings.onChange}
      />
      {(supportsMeetingAx || viaExtension) && (
        <>
          <SettingSwitchRow
            title={<Trans>Post recording disclosure in meeting chat</Trans>}
            description={
              viaExtension ? (
                <Trans>
                  The browser extension tells participants in Google Meet; this
                  does not confirm consent.
                </Trans>
              ) : (
                <Trans>
                  Tell participants when listening starts; this does not confirm
                  consent.
                </Trans>
              )
            }
            checked={meetingDisclosureAutoPost.value}
            onChange={meetingDisclosureAutoPost.onChange}
          />
          <SettingSwitchRow
            title={<Trans>Capture meeting chat in Memos</Trans>}
            description={
              viaExtension ? (
                <Trans>
                  Save the Google Meet chat that the browser extension sees
                  while its panel is open.
                </Trans>
              ) : (
                <Trans>
                  Save visible chat from supported meetings using Accessibility.
                </Trans>
              )
            }
            checked={captureMeetingChat.value}
            onChange={captureMeetingChat.onChange}
          />
        </>
      )}
      <SettingSwitchRow
        id="capture-shared-screens"
        title={<Trans>Capture shared screens in Memos</Trans>}
        description={
          currentPlatform === "linux" ? (
            <Trans>
              Save slides and screens others share in meetings. Works only for
              call apps that run through X11, not native Wayland ones.
            </Trans>
          ) : (
            <Trans>
              Save slides and screens others share in meetings. Requires Screen
              Recording.
            </Trans>
          )
        }
        checked={captureSharedScreens.value}
        onChange={captureSharedScreens.onChange}
      />
      {captureSharedScreens.value && <ScreenDescriptionsSetting />}
      {supportsScreenRecording && <ScreenVideoSetting />}
      <SettingSwitchRow
        id="auto-summary"
        title={<Trans>Summarize automatically</Trans>}
        description={
          <Trans>
            Write the summary as soon as a meeting ends or a recording is
            transcribed. When off, choose Generate summary in the note's Summary
            tab.
          </Trans>
        }
        checked={autoSummary.value}
        onChange={autoSummary.onChange}
      />
      <SuggestFolderSetting />
      <SettingSwitchRow
        id="live-chapters"
        title={<Trans>Live chapters</Trans>}
        description={
          <Trans>
            Split the transcript into topics while you record, using your
            Intelligence model. Sends new transcript to it about every three
            minutes.
          </Trans>
        }
        checked={liveChapters.value}
        onChange={liveChapters.onChange}
      />
      <SettingSwitchRow
        id="floating-bar"
        title={<Trans>Show floating bar</Trans>}
        description={
          <Trans>Control listening without reopening Librelog.</Trans>
        }
        checked={floatingBar.value}
        onChange={floatingBar.onChange}
      />
    </div>
  );
}

function ScreenVideoSetting() {
  const checked = useConfigValue("meeting_screen_video");
  const setChecked = useSetSettingValue("meeting_screen_video");
  return (
    <SettingSwitchRow
      id="meeting-screen-video"
      title={<Trans>Record the screen in meetings</Trans>}
      description={
        <Trans>
          Experimental. Records your whole screen, without sound, while a
          meeting records, and plays it in the note in step with the recording.
          Videos take a lot of disk space. Uses Screenshots and recordings, so
          only one screen recording can run at a time.
        </Trans>
      }
      checked={checked}
      onChange={setChecked}
    />
  );
}

function SuggestFolderSetting() {
  const checked = useConfigValue("summary_suggest_folder");
  const setChecked = useSetSettingValue("summary_suggest_folder");
  return (
    <SettingSwitchRow
      id="suggest-folder"
      title={<Trans>Suggest a folder</Trans>}
      description={
        <Trans>
          After the summary of a meeting in no folder, ask your Intelligence
          model which of your folders fits it, and offer to move it there.
        </Trans>
      }
      checked={checked}
      onChange={setChecked}
    />
  );
}
