import { t } from "@lingui/core/macro";

import { commands as notificationCommands } from "@anlg/plugin-notification";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { isMainWebviewWindow } from "./window-control";

import { useConfigValue } from "~/shared/config";
import { useLatestRef } from "~/shared/hooks/useLatestRef";
import type { ListenerStore } from "~/store/zustand/listener";

// A recording left running after everyone has gone would otherwise fill the
// disk overnight.
export const RECORDING_TIME_LIMIT_SECONDS = 12 * 60 * 60;

type LiveSnapshot = {
  status: string;
  sessionId: string | null;
  seconds: number;
};

export function getSessionReachingTimeLimit(
  live: LiveSnapshot,
  previous: LiveSnapshot,
): string | null {
  if (
    live.status !== "active" ||
    !live.sessionId ||
    live.seconds < RECORDING_TIME_LIMIT_SECONDS
  ) {
    return null;
  }
  const alreadyOver =
    previous.status === "active" &&
    previous.sessionId === live.sessionId &&
    previous.seconds >= RECORDING_TIME_LIMIT_SECONDS;
  return alreadyOver ? null : live.sessionId;
}

export function useRecordingTimeLimit(store: ListenerStore) {
  const notificationsDisabled = useConfigValue("notification_disabled");
  const notificationsDisabledRef = useLatestRef(notificationsDisabled);

  useMountEffect(() => {
    if (!isMainWebviewWindow()) {
      return;
    }

    return store.subscribe((state, previousState) => {
      const sessionId = getSessionReachingTimeLimit(
        state.live,
        previousState.live,
      );
      if (!sessionId) {
        return;
      }

      state.stop();
      const title = t`Recording stopped`;
      const message = t`The recording reached the 12-hour limit.`;
      toast.info(title, {
        id: `recording-time-limit:${sessionId}`,
        description: message,
        duration: Infinity,
      });
      if (notificationsDisabledRef.current) {
        return;
      }
      void notificationCommands
        .showNotification({
          key: `recording-time-limit:${sessionId}`,
          title,
          message,
          timeout: null,
          source: { type: "session", session_id: sessionId },
          start_time: null,
          participants: null,
          event_details: null,
          action_label: null,
          action: null,
          action_menu: null,
          action_variant: null,
          options: null,
          footer: null,
          icon: null,
        })
        .catch((error) =>
          console.error("[listener] failed to show the time limit", error),
        );
    });
  });
}
