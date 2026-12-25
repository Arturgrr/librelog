import { t } from "@lingui/core/macro";
import { useEffect, useState } from "react";
import { useStore } from "zustand";

import { toast } from "@anlg/ui/components/ui/toast";

import { useAITask } from "~/ai/contexts";
import { useAnnotateStatus } from "~/annotate/state";
import { useCaptureStatus } from "~/capture/state";
import { flushDatabaseWritesWithin } from "~/db/write-queue";
import { useDictationStatus } from "~/dictation/state";
import type { DesktopUpdateControl } from "~/main/update-banner";
import { flushAllCanonicalSessionEditors } from "~/session/editor-activity";
import { useConfigValue } from "~/shared/config";
import { useLatestRef } from "~/shared/hooks/useLatestRef";
import { flushNoteWindowsWithin } from "~/shared/note-window-flush";
import { canSelfUpdate } from "~/shared/self-update";
import { listenerStore } from "~/store/zustand/listener/instance";

export const RESTART_COUNTDOWN_SECONDS = 30;
const TOAST_ID = "restart-to-update";
const FLUSH_TIMEOUT_MS = 5_000;

/** What is typed reaches the database first: the editors save a moment later. */
async function saveEverything() {
  flushAllCanonicalSessionEditors();
  await Promise.all([
    flushDatabaseWritesWithin(FLUSH_TIMEOUT_MS),
    flushNoteWindowsWithin(FLUSH_TIMEOUT_MS),
  ]);
}

/** Whether restarting now would cut off a recording or work on one. */
function useBusy() {
  const meeting = useStore(
    listenerStore,
    (state) =>
      state.live.status !== "inactive" ||
      state.live.loading ||
      Object.values(state.batch).some((job) => !job.isComplete && !job.error),
  );
  const dictation = useDictationStatus(
    (state) => state.phase !== "idle" || state.capturing || state.pending > 0,
  );
  const annotate = useAnnotateStatus((state) => state.phase !== "idle");
  const capture = useCaptureStatus((state) => state.phase !== "idle");
  const writing = useAITask((state) =>
    Object.values(state.tasks).some((task) => task?.status === "generating"),
  );
  return meeting || dictation || annotate || capture || writing;
}

/**
 * With "Restart by itself to update" on, restarts Librelog into an update that
 * is ready once nothing records, after a countdown the person can stop.
 * Returns whether the countdown shows, in place of the update's own card.
 */
export function useRestartToUpdate(update: DesktopUpdateControl): boolean {
  const enabled =
    useConfigValue("restart_to_update") === true &&
    useConfigValue("automatic_updates") === true;
  const busy = useBusy();
  const busyRef = useLatestRef(busy);
  const [stopped, setStopped] = useState<string | null>(null);
  const install = useLatestRef(update.installUpdate);
  const { version } = update;
  const counting =
    enabled &&
    !busy &&
    canSelfUpdate() &&
    update.status === "ready" &&
    !update.installing &&
    version !== null &&
    version !== stopped;

  useEffect(() => {
    if (!counting) return;
    const endsAt = Date.now() + RESTART_COUNTDOWN_SECONDS * 1_000;
    let restarted = false;
    const show = () => {
      const seconds = Math.max(0, Math.ceil((endsAt - Date.now()) / 1_000));
      toast.message(t`Restarting to update in ${seconds} s`, {
        id: TOAST_ID,
        description: t`Librelog ${version} is ready to install`,
        duration: Infinity,
        dismissible: false,
        action: { label: t`Not now`, onClick: () => setStopped(version) },
      });
      if (seconds > 0 || restarted) return;
      restarted = true;
      clearInterval(timer);
      setStopped(version);
      void saveEverything()
        .catch((error) =>
          console.error("[updater] unsaved writes before the restart", error),
        )
        .then(() => {
          // Something may have started meanwhile; the update stays ready.
          if (!busyRef.current) install.current();
        });
    };
    const timer = setInterval(show, 1_000);
    show();
    return () => {
      clearInterval(timer);
      toast.dismiss(TOAST_ID);
    };
  }, [busyRef, counting, install, version]);

  return counting;
}
