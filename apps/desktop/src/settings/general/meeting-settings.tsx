import { Trans } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import {
  AutoRecordAppsSetting,
  ForgotToRecordSetting,
} from "./auto-record-apps";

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
  const supportsMicDetection = currentPlatform !== "windows";
  const supportsScreenCapture =
    currentPlatform === "macos" || currentPlatform === "windows";

  return (
    <div className="flex flex-col gap-4">
      {supportsMicDetection && (
        <>
          <AutoRecordAppsSetting />
          <ForgotToRecordSetting />
          <SettingSwitchRow
            id="stop-when-meeting-ends"
            title={<Trans>Stop when meeting ends</Trans>}
            description={
              <Trans>
                Stop listening when your call ends. Recordings you started
                yourself ask first.
              </Trans>
            }
            checked={autoStopMeetings.value}
            onChange={autoStopMeetings.onChange}
          />
        </>
      )}
      {supportsMeetingAx && (
        <>
          <SettingSwitchRow
            title={<Trans>Post recording disclosure in meeting chat</Trans>}
            description={
              <Trans>
                Tell participants when listening starts; this does not confirm
                consent.
              </Trans>
            }
            checked={meetingDisclosureAutoPost.value}
            onChange={meetingDisclosureAutoPost.onChange}
          />
          <SettingSwitchRow
            title={<Trans>Capture meeting chat in Memos</Trans>}
            description={
              <Trans>
                Save visible chat from supported meetings using Accessibility.
              </Trans>
            }
            checked={captureMeetingChat.value}
            onChange={captureMeetingChat.onChange}
          />
        </>
      )}
      {supportsScreenCapture && (
        <SettingSwitchRow
          id="capture-shared-screens"
          title={<Trans>Capture shared screens in Memos</Trans>}
          description={
            <Trans>
              Save slides and screens others share in meetings. Requires Screen
              Recording.
            </Trans>
          }
          checked={captureSharedScreens.value}
          onChange={captureSharedScreens.onChange}
        />
      )}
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
