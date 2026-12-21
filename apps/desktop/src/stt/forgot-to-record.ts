import { t } from "@lingui/core/macro";

import { toast } from "@anlg/ui/components/ui/toast";

import { markRecordingStartedFromDetection } from "./detected-recordings";

import { liveQueryClient } from "~/db";
import { listenerStore } from "~/store/zustand/listener/instance";
import { useTabs } from "~/store/zustand/tabs";

/** How long the offer waits before it starts recording on its own. */
export const FORGOT_TO_RECORD_COUNTDOWN_SECONDS = 5;

export type ForgotToRecordDeps = {
  /** The note open in front, when the window shows one. */
  openNote: () => string | null;
  /** Whether nothing records or is starting. */
  idle: () => boolean;
  /** Whether the note already has a recording. */
  recorded: (sessionId: string) => Promise<boolean>;
  record: (sessionId: string) => void;
  show: (secondsLeft: number, cancel: () => void) => void;
  dismiss: () => void;
};

let pending: { cancel: () => void } | null = null;

/**
 * Another app opened the microphone while a note that never recorded is
 * open: it starts recording that note after a short countdown, unless the
 * person cancels. Says whether it made the offer.
 */
export async function offerToRecordOpenNote(
  deps: ForgotToRecordDeps,
): Promise<boolean> {
  if (pending || !deps.idle()) return false;
  const sessionId = deps.openNote();
  if (!sessionId) return false;
  if (await deps.recorded(sessionId).catch(() => true)) return false;
  if (!deps.idle() || deps.openNote() !== sessionId) return false;

  let secondsLeft = FORGOT_TO_RECORD_COUNTDOWN_SECONDS;
  let timer: ReturnType<typeof setInterval> | undefined;
  const offer = {
    cancel: () => {
      clearInterval(timer);
      pending = null;
      deps.dismiss();
    },
  };
  pending = offer;
  deps.show(secondsLeft, offer.cancel);
  timer = setInterval(() => {
    secondsLeft -= 1;
    if (pending !== offer) {
      clearInterval(timer);
      return;
    }
    if (secondsLeft > 0) {
      deps.show(secondsLeft, offer.cancel);
      return;
    }
    clearInterval(timer);
    pending = null;
    deps.dismiss();
    // The person may have moved on, or started recording themselves.
    if (deps.idle() && deps.openNote() === sessionId) deps.record(sessionId);
  }, 1_000);
  return true;
}

export async function noteHasRecording(sessionId: string): Promise<boolean> {
  const rows = await liveQueryClient.execute<{ found: number }>(
    `SELECT 1 AS found FROM transcripts
     WHERE session_id = ? AND deleted_at IS NULL LIMIT 1`,
    [sessionId],
  );
  return rows.length > 0;
}

const TOAST_ID = "forgot-to-record";

export function showForgotToRecord(secondsLeft: number, cancel: () => void) {
  toast.info(t`Forgot to record?`, {
    id: TOAST_ID,
    description: t`Recording this note starts in ${secondsLeft} s.`,
    duration: Infinity,
    action: { label: t`Cancel`, onClick: cancel },
  });
}

export function dismissForgotToRecord() {
  toast.dismiss(TOAST_ID);
}

/** The offer as the app makes it, for the call `apps` started. */
export function offerToRecordForgottenNote(
  apps: { id: string }[],
): Promise<boolean> {
  return offerToRecordOpenNote({
    openNote: () => {
      if (document.visibilityState !== "visible") return null;
      const tab = useTabs.getState().currentTab;
      return tab?.type === "sessions" ? tab.id : null;
    },
    idle: () => {
      const { status, loading } = listenerStore.getState().live;
      const starting = useTabs
        .getState()
        .tabs.some(
          (tab) => tab.type === "sessions" && Boolean(tab.state.autoStart),
        );
      return status === "inactive" && !loading && !starting;
    },
    recorded: noteHasRecording,
    record: (sessionId) => {
      markRecordingStartedFromDetection(sessionId);
      if (apps.length > 0)
        listenerStore.getState().setTriggerAppIds(apps.map((app) => app.id));
      void import("~/shared/useNewNote").then(({ openSessionAndListen }) =>
        openSessionAndListen(sessionId, { behavior: "current" }),
      );
    },
    show: showForgotToRecord,
    dismiss: dismissForgotToRecord,
  });
}
