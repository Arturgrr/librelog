import { t } from "@lingui/core/macro";

import type {
  AppControlOutcome,
  AppControlRequest,
} from "@anlg/plugin-local-api";
import { commands as windowsCommands } from "@anlg/plugin-windows";
import { toast } from "@anlg/ui/components/ui/toast";

import { annotateFromElsewhere } from "~/annotate/lifecycle";
import { liveQueryClient } from "~/db";
import {
  openNewNote,
  startMeetingInBackground,
  startSessionInBackground,
} from "~/shared/useNewNote";
import { listenerStore } from "~/store/zustand/listener/instance";
import { useTabs } from "~/store/zustand/tabs";

const failed = (code: string, message: string): AppControlOutcome => ({
  type: "failed",
  code,
  message,
});

const done = (
  changed: boolean,
  sessionId: string | null = listenerStore.getState().live.sessionId,
): AppControlOutcome => ({ type: "done", changed, sessionId });

/** Says who did it, for a change the person did not make on this screen. */
function tell(message: string, from: string | null, sessionId: string | null) {
  toast.info(message, {
    description: from ?? undefined,
    action: sessionId
      ? {
          label: t`See`,
          onClick: () => {
            useTabs.getState().openNew({ type: "sessions", id: sessionId });
            void windowsCommands.windowShow({ type: "main" });
          },
        }
      : undefined,
  });
}

async function start(
  sessionId: string | null,
  from: string | null,
): Promise<AppControlOutcome> {
  const { live } = listenerStore.getState();
  if (live.status !== "inactive" || live.loading)
    return failed("busy", "Librelog is already recording a meeting.");
  if (!sessionId) {
    void startMeetingInBackground();
    return done(true, null);
  }
  const rows = await liveQueryClient.execute<{ id: string }>(
    "SELECT id FROM sessions WHERE id = ? AND deleted_at IS NULL",
    [sessionId],
  );
  if (rows.length === 0) return failed("not_found", "There is no such note.");
  startSessionInBackground(sessionId);
  if (from) tell(t`Recording started`, from, sessionId);
  return done(true, sessionId);
}

/**
 * Carries out what an agent, a script or a device key asked through the
 * local API, as the app's own buttons would.
 */
export async function answerAppControl({
  action,
  sessionId = null,
  from = null,
}: Omit<AppControlRequest, "id">): Promise<AppControlOutcome> {
  const { live, stop, setPaused, setMicMutedByYou } = listenerStore.getState();
  const recording = live.status === "active";
  const current = live.sessionId;

  switch (action) {
    case "meeting_start":
      return start(sessionId, from);
    case "meeting_toggle":
      if (!recording) return start(null, from);
      stop();
      return done(true, current);
    case "meeting_stop":
      if (!recording) return done(false);
      stop();
      if (from) tell(t`Recording stopped`, from, current);
      return done(true, current);
    case "meeting_pause":
    case "meeting_resume":
    case "meeting_toggle_pause": {
      const paused =
        action === "meeting_toggle_pause"
          ? !live.paused
          : action === "meeting_pause";
      if (!recording || live.paused === paused) return done(false);
      await setPaused(paused);
      if (listenerStore.getState().live.paused !== paused) {
        // The store follows the native event, which may come a moment later.
        await new Promise((resolve) => setTimeout(resolve, 300));
        if (listenerStore.getState().live.paused !== paused)
          return failed("failed", "The recording could not change.");
      }
      if (from)
        tell(
          paused ? t`Recording paused` : t`Recording resumed`,
          from,
          current,
        );
      return done(true, current);
    }
    case "meeting_mute":
    case "meeting_unmute":
    case "meeting_toggle_mute": {
      const muted =
        action === "meeting_toggle_mute"
          ? !live.mutedBy.you
          : action === "meeting_mute";
      if (!recording || live.mutedBy.you === muted) return done(false);
      setMicMutedByYou(muted);
      return done(true, current);
    }
    case "show":
      await windowsCommands.windowShow({ type: "main" });
      return done(true);
    case "new_note":
      openNewNote();
      await windowsCommands.windowShow({ type: "main" });
      return done(true);
    case "annotate":
      return annotateFromElsewhere()
        ? done(true)
        : failed(
            "turned_off",
            "Annotate is off. Turn it on in Librelog's Settings.",
          );
  }
}
