import { useQueryClient } from "@tanstack/react-query";

import {
  commands as localApi,
  events as localApiEvents,
} from "@anlg/plugin-local-api";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { createBrowserMeetingController } from "./controller";

import { getStoredSettingValues, useSettingsReady } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import {
  recordDetectedMeetingInBackground,
  TRAY_RECORDING_TIMEOUT_MS,
} from "~/shared/useNewNote";
import { listenerStore } from "~/store/zustand/listener/instance";
import { receiveBrowserMeetingChat } from "~/stt/meeting-chat-capture";
import {
  finishBrowserDisclosure,
  MEETING_DISCLOSURE_MESSAGE,
  leaveDisclosureToBrowser,
} from "~/stt/meeting-disclosure";
import { observeCallPage } from "~/stt/speaker-context-capture";

export const BROWSER_MEETING_STATUS_QUERY_KEY = [
  "browser-meeting-status",
] as const;

let bridgeChange: Promise<unknown> = Promise.resolve();

// Turns the bridge on or off one change at a time, in order.
function changeBridge(on: boolean) {
  const change = bridgeChange.then(async () => {
    if (on) await localApi.startBrowserMeetingBridge();
    else await localApi.stopBrowserMeetingBridge();
  });
  bridgeChange = change.catch(console.error);
  return bridgeChange;
}

/** Serves Librelog's browser extension while it is turned on in Settings. */
export function BrowserMeetingLifecycle() {
  const settingsReady = useSettingsReady();
  const enabled = useConfigValue("browser_extension_enabled");
  if (!settingsReady || !enabled) return null;
  return <BrowserMeetingBridge />;
}

function BrowserMeetingBridge() {
  const queryClient = useQueryClient();

  useMountEffect(() => {
    // Read when a call starts, so a change in Settings applies to the next one.
    let camera: string | null = null;
    let postNotice = false;
    let keepsChat = false;
    const controller = createBrowserMeetingController({
      recorder: () => {
        const { live } = listenerStore.getState();
        return {
          sessionId: live.sessionId,
          active: live.status === "active",
          idle: live.status === "inactive" && !live.loading,
          paused: live.paused,
        };
      },
      record: (onCreated) => recordDetectedMeetingInBackground([], onCreated),
      pause: (paused) => void listenerStore.getState().setPaused(paused),
      stop: () => listenerStore.getState().stop(),
      send: (connection, event) =>
        void localApi
          .sendBrowserMeetingEvent(connection, event)
          .catch(console.error),
      look: observeCallPage,
      claimNotice: (sessionId) => {
        if (!postNotice) return null;
        leaveDisclosureToBrowser(sessionId);
        return MEETING_DISCLOSURE_MESSAGE;
      },
      noticePosted: (sessionId, outcome) =>
        void finishBrowserDisclosure(sessionId, outcome),
      keepsChat: () => keepsChat,
      chat: receiveBrowserMeetingChat,
      camera: () => camera,
      cameraChosen: (outcome) => {
        if (["chosen", "already_using", "already_tried"].includes(outcome))
          return;
        console.warn("[browser-meeting] the camera was not chosen", outcome);
      },
      startTimeoutMs: TRAY_RECORDING_TIMEOUT_MS,
    });

    const refresh = () =>
      queryClient.invalidateQueries({
        queryKey: BROWSER_MEETING_STATUS_QUERY_KEY,
      });
    const unsubscribe = listenerStore.subscribe(controller.follow);
    const unlisten = localApiEvents.browserMeetingReceived.listen(
      async ({ payload: { connection, message } }) => {
        if (message.type === "meeting_start") {
          try {
            const { values } = await getStoredSettingValues();
            camera = String(values.browser_extension_camera ?? "").trim();
            postNotice = values.consent_auto_send_chat === true;
            keepsChat = values.capture_meeting_chat === true;
          } catch (error) {
            toast.error(String(error));
          }
        }
        controller.receive(connection, message);
      },
    );
    void unlisten.then(() => changeBridge(true)).then(refresh);

    return () => {
      unsubscribe();
      void unlisten.then((stop) => stop());
      void changeBridge(false).then(refresh);
    };
  });

  return null;
}
