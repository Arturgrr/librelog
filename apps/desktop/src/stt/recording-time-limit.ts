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

// How often the limit is checked besides on the recording's own updates,
// and how long a stop that left the recording running waits to be retried.
export const RECORDING_TIME_LIMIT_CHECK_MS = 30_000;

type LiveSnapshot = {
  status: string;
  sessionId: string | null;
  seconds: number;
  paused?: boolean;
};

// Measured on the wall clock from when the recording started, so a hidden
// window whose one-second ticks are throttled still stops it on time. A stop
// that left it running is retried; only the first one is announced.
export function createRecordingTimeLimit(now: () => number = Date.now) {
  let tracked: {
    sessionId: string;
    startedAt: number;
    stoppedAt: number | null;
  } | null = null;

  return (live: LiveSnapshot): { sessionId: string; first: boolean } | null => {
    // `seconds` leaves pauses out, so tracking again from it once a pause
    // ends counts only the time recorded.
    if (live.status !== "active" || !live.sessionId || live.paused) {
      tracked = null;
      return null;
    }
    const startedAt = now() - live.seconds * 1000;
    if (tracked?.sessionId !== live.sessionId) {
      tracked = { sessionId: live.sessionId, startedAt, stoppedAt: null };
    } else {
      // A window that reattaches learns the elapsed time after it sees the
      // recording.
      tracked.startedAt = Math.min(tracked.startedAt, startedAt);
    }
    if (now() - tracked.startedAt < RECORDING_TIME_LIMIT_SECONDS * 1000) {
      return null;
    }
    if (
      tracked.stoppedAt !== null &&
      now() - tracked.stoppedAt < RECORDING_TIME_LIMIT_CHECK_MS
    ) {
      return null;
    }
    const first = tracked.stoppedAt === null;
    tracked.stoppedAt = now();
    return { sessionId: live.sessionId, first };
  };
}

export function useRecordingTimeLimit(store: ListenerStore) {
  const notificationsDisabled = useConfigValue("notification_disabled");
  const notificationsDisabledRef = useLatestRef(notificationsDisabled);

  useMountEffect(() => {
    if (!isMainWebviewWindow()) {
      return;
    }

    const reached = createRecordingTimeLimit();
    const check = () => {
      const state = store.getState();
      const limit = reached(state.live);
      if (!limit) {
        return;
      }
      const { sessionId, first } = limit;

      state.stop();
      if (!first) {
        return;
      }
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
    };

    const unsubscribe = store.subscribe(check);
    const interval = setInterval(check, RECORDING_TIME_LIMIT_CHECK_MS);
    return () => {
      unsubscribe();
      clearInterval(interval);
    };
  });
}
