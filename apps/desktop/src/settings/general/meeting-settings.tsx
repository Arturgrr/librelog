import { Trans } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import { ScreenDescriptionsSetting } from "./screen-descriptions";

import { SettingToggle } from "~/settings/toggle";
import { useConfigValue } from "~/shared/config";

/** What Librelog does with the call's own chat. */
export function MeetingChatSettings() {
  const currentPlatform = platform();
  const supportsMeetingAx =
    currentPlatform === "macos" || currentPlatform === "linux";
  // On Windows only the browser extension reaches the call's chat.
  const viaExtension =
    useConfigValue("browser_extension_enabled") && !supportsMeetingAx;
  if (!supportsMeetingAx && !viaExtension) return null;
  return (
    <>
      <SettingToggle
        setting="consent_auto_send_chat"
        title={<Trans>Post recording disclosure in meeting chat</Trans>}
        description={
          viaExtension ? (
            <Trans>
              The browser extension tells participants in Google Meet; this does
              not confirm consent.
            </Trans>
          ) : (
            <Trans>
              Tell participants when listening starts; this does not confirm
              consent.
            </Trans>
          )
        }
      />
      <SettingToggle
        setting="capture_meeting_chat"
        title={<Trans>Capture meeting chat in Memos</Trans>}
        description={
          viaExtension ? (
            <Trans>
              Save the Google Meet chat that the browser extension sees while
              its panel is open.
            </Trans>
          ) : (
            <Trans>
              Save visible chat from supported meetings using Accessibility.
            </Trans>
          )
        }
      />
    </>
  );
}

/** The pictures and the video a meeting keeps of the screen. */
export function SharedScreenSettings() {
  const currentPlatform = platform();
  const captured = useConfigValue("capture_shared_screens");
  // Where Capture records the screen.
  const supportsScreenRecording =
    currentPlatform === "macos" || currentPlatform === "linux";
  return (
    <>
      <SettingToggle
        setting="capture_shared_screens"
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
      />
      {captured && <ScreenDescriptionsSetting />}
      {supportsScreenRecording && (
        <SettingToggle
          setting="meeting_screen_video"
          id="meeting-screen-video"
          title={<Trans>Record the screen in meetings</Trans>}
          description={
            <Trans>
              Experimental. Records your whole screen, without sound, while a
              meeting records, and plays it in the note in step with the
              recording. Videos take a lot of disk space. Uses Screenshots and
              recordings, so only one screen recording can run at a time.
            </Trans>
          }
        />
      )}
    </>
  );
}
