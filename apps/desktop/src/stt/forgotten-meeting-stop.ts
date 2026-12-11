import { t } from "@lingui/core/macro";

import { commands as notificationCommands } from "@anlg/plugin-notification";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { isMainWebviewWindow } from "./window-control";

import { useConfigValue } from "~/shared/config";
import { useLatestRef } from "~/shared/hooks/useLatestRef";
import type { ListenerStore } from "~/store/zustand/listener";

export const FORGOTTEN_MEETING_COUNTDOWN_SECONDS = 60;
// The level, from 0 to 1 over 60 dB, that counts as sound: about -42 dBFS,
// above a quiet room's hum and below speech.
const AUDIBLE_LEVEL = 0.3;
// Sound has to last this long to count, so a click or a cough doesn't keep a
// forgotten recording going.
const SOUND_MS = 2_000;
// A computer that slept between two checks heard nothing in between.
const MAX_TICK_MS = 5_000;
const NOTIFICATION_KEY_PREFIX = "forgotten-meeting:";

export type ForgottenMeetingReason =
  | { type: "silence"; minutes: number }
  | { type: "duration"; hours: number };

export type ForgottenMeetingStep =
  | {
      type: "countdown";
      sessionId: string;
      reason: ForgottenMeetingReason;
      secondsLeft: number;
      first: boolean;
    }
  | { type: "resumed"; sessionId: string }
  | { type: "stop"; sessionId: string; reason: ForgottenMeetingReason };

type LiveSnapshot = {
  status: string;
  sessionId: string | null;
  seconds: number;
  paused?: boolean;
  amplitude: { mic: number; speaker: number };
};

/**
 * Decides, once a second, when a recording nobody seems to attend stops:
 * after `silenceMinutes` without sound on either channel or `maxHours` in
 * all, each after a countdown that sound or Keep recording ends. Zero turns
 * either off.
 */
export function createForgottenMeetingWatch(now: () => number = Date.now) {
  let tracked: {
    sessionId: string;
    startedAt: number;
    lastTick: number;
    silentMs: number;
    soundMs: number;
    durationKept: boolean;
    countdown: { reason: ForgottenMeetingReason; endsAt: number } | null;
  } | null = null;

  const tick = (
    live: LiveSnapshot,
    limits: { silenceMinutes: number; maxHours: number },
  ): ForgottenMeetingStep | null => {
    // A paused recording hears nothing on purpose: the pause counts toward
    // neither limit, and silence starts over when it resumes.
    if (live.status !== "active" || !live.sessionId || live.paused) {
      const ended = tracked?.countdown ? tracked.sessionId : null;
      tracked = null;
      return ended ? { type: "resumed", sessionId: ended } : null;
    }
    const at = now();
    if (tracked?.sessionId !== live.sessionId) {
      tracked = {
        sessionId: live.sessionId,
        startedAt: at - live.seconds * 1000,
        lastTick: at,
        silentMs: 0,
        soundMs: 0,
        durationKept: false,
        countdown: null,
      };
    }
    const elapsed = Math.min(Math.max(0, at - tracked.lastTick), MAX_TICK_MS);
    tracked.lastTick = at;
    if (Math.max(live.amplitude.mic, live.amplitude.speaker) >= AUDIBLE_LEVEL) {
      tracked.soundMs += elapsed;
      if (tracked.soundMs >= SOUND_MS) tracked.silentMs = 0;
    } else {
      tracked.soundMs = 0;
      tracked.silentMs += elapsed;
    }

    const { countdown, sessionId } = tracked;
    if (countdown) {
      const limit =
        countdown.reason.type === "silence"
          ? limits.silenceMinutes
          : limits.maxHours;
      // Turned off to Never during it, its countdown ends as sound ends one.
      if (
        limit <= 0 ||
        (countdown.reason.type === "silence" && tracked.silentMs === 0)
      ) {
        tracked.countdown = null;
        return { type: "resumed", sessionId };
      }
      if (at >= countdown.endsAt) {
        tracked.countdown = null;
        return { type: "stop", sessionId, reason: countdown.reason };
      }
      return {
        type: "countdown",
        sessionId,
        reason: countdown.reason,
        secondsLeft: Math.ceil((countdown.endsAt - at) / 1000),
        first: false,
      };
    }

    let reason: ForgottenMeetingReason | null = null;
    if (
      limits.silenceMinutes > 0 &&
      tracked.silentMs >= limits.silenceMinutes * 60_000
    ) {
      reason = { type: "silence", minutes: limits.silenceMinutes };
    } else if (
      limits.maxHours > 0 &&
      !tracked.durationKept &&
      at - tracked.startedAt >= limits.maxHours * 3_600_000
    ) {
      reason = { type: "duration", hours: limits.maxHours };
    }
    if (!reason) return null;
    tracked.countdown = {
      reason,
      endsAt: at + FORGOTTEN_MEETING_COUNTDOWN_SECONDS * 1000,
    };
    return {
      type: "countdown",
      sessionId,
      reason,
      secondsLeft: FORGOTTEN_MEETING_COUNTDOWN_SECONDS,
      first: true,
    };
  };

  // Silence is counted again from now; a duration limit doesn't come back.
  const keepRecording = (sessionId: string) => {
    if (tracked?.sessionId !== sessionId || !tracked.countdown) return false;
    if (tracked.countdown.reason.type === "duration") {
      tracked.durationKept = true;
    }
    tracked.countdown = null;
    tracked.silentMs = 0;
    return true;
  };

  return { tick, keepRecording };
}

let activeWatch: ReturnType<typeof createForgottenMeetingWatch> | null = null;

function countdownToastId(sessionId: string) {
  return `forgotten-meeting:${sessionId}`;
}

function keepRecording(sessionId: string) {
  if (activeWatch?.keepRecording(sessionId)) {
    toast.dismiss(countdownToastId(sessionId));
  }
}

/** The system notification's Keep recording was chosen; true if it was ours. */
export function handleForgottenMeetingNotification(
  type: string,
  key: string,
): boolean {
  if (!key.startsWith(NOTIFICATION_KEY_PREFIX)) return false;
  if (type === "notification_accept") {
    keepRecording(key.slice(NOTIFICATION_KEY_PREFIX.length));
  }
  return true;
}

function describeCountdown(reason: ForgottenMeetingReason, seconds: number) {
  if (reason.type === "silence") {
    const minutes = reason.minutes;
    return t`Nothing has been heard for ${minutes} minutes. Librelog stops recording in ${seconds} seconds.`;
  }
  const hours = reason.hours;
  return hours === 1
    ? t`This meeting has been recording for an hour. Librelog stops recording in ${seconds} seconds.`
    : t`This meeting has been recording for ${hours} hours. Librelog stops recording in ${seconds} seconds.`;
}

function describeStop(reason: ForgottenMeetingReason) {
  if (reason.type === "silence") {
    const minutes = reason.minutes;
    return t`Nothing was heard for ${minutes} minutes.`;
  }
  const hours = reason.hours;
  return hours === 1
    ? t`The meeting reached the 1-hour limit you set.`
    : t`The meeting reached the ${hours}-hour limit you set.`;
}

function notify(
  sessionId: string,
  key: string,
  title: string,
  message: string,
  countdown: boolean,
) {
  void notificationCommands
    .showNotification({
      key,
      title,
      message,
      timeout: countdown
        ? { secs: FORGOTTEN_MEETING_COUNTDOWN_SECONDS, nanos: 0 }
        : null,
      source: countdown ? null : { type: "session", session_id: sessionId },
      start_time: null,
      participants: null,
      event_details: null,
      action_label: countdown ? t`Keep recording` : null,
      action: null,
      action_menu: null,
      action_variant: null,
      options: null,
      footer: null,
      icon: null,
    })
    .catch((error) =>
      console.error("[listener] failed to show the forgotten meeting", error),
    );
}

export function useForgottenMeetingStop(store: ListenerStore) {
  const silenceMinutes = useConfigValue("meeting_silence_stop_minutes");
  const maxHours = useConfigValue("meeting_max_duration_hours");
  const notificationsDisabled = useConfigValue("notification_disabled");
  const latest = useLatestRef({
    silenceMinutes,
    maxHours,
    notificationsDisabled,
  });

  useMountEffect(() => {
    if (!isMainWebviewWindow()) {
      return;
    }

    const watch = createForgottenMeetingWatch();
    activeWatch = watch;
    const check = () => {
      const state = store.getState();
      const { silenceMinutes, maxHours, notificationsDisabled } =
        latest.current;
      const step = watch.tick(state.live, { silenceMinutes, maxHours });
      if (!step) return;
      const id = countdownToastId(step.sessionId);
      if (step.type === "resumed") {
        toast.dismiss(id);
        return;
      }
      if (step.type === "countdown") {
        const title = t`Still in a meeting?`;
        toast.warning(title, {
          id,
          duration: Infinity,
          description: describeCountdown(step.reason, step.secondsLeft),
          action: {
            label: t`Keep recording`,
            onClick: () => keepRecording(step.sessionId),
          },
        });
        if (step.first && !notificationsDisabled) {
          notify(
            step.sessionId,
            `${NOTIFICATION_KEY_PREFIX}${step.sessionId}`,
            title,
            describeCountdown(step.reason, FORGOTTEN_MEETING_COUNTDOWN_SECONDS),
            true,
          );
        }
        return;
      }
      toast.dismiss(id);
      state.stop();
      const title = t`Recording stopped`;
      const message = describeStop(step.reason);
      toast.info(title, {
        id: `forgotten-meeting-stopped:${step.sessionId}`,
        description: message,
        duration: Infinity,
      });
      if (!notificationsDisabled) {
        notify(
          step.sessionId,
          `forgotten-meeting-stopped:${step.sessionId}`,
          title,
          message,
          false,
        );
      }
    };

    const interval = setInterval(check, 1000);
    return () => {
      clearInterval(interval);
      if (activeWatch === watch) activeWatch = null;
    };
  });
}
