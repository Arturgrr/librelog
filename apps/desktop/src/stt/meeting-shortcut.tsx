import { create } from "zustand";

import { commands as shortcuts, events } from "@anlg/plugin-shortcut";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { waitForDictationCleanup } from "~/dictation/lifecycle";
import { waitForPasteLastCleanup } from "~/dictation/paste-last";
import { shortcutsReleased, useDictationStatus } from "~/dictation/state";
import { waitForTypedTextCleanup } from "~/dictation/typed-text";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { useSettingsReady } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import { startMeetingInBackground } from "~/shared/useNewNote";
import { listenerStore } from "~/store/zustand/listener/instance";

export const useMeetingShortcutStatus = create<{ error: string | null }>(
  () => ({ error: null }),
);

let registration: Promise<void> = Promise.resolve();

export function waitForMeetingShortcutCleanup() {
  return registration;
}

function describe(error: unknown) {
  return localizeExternalMessage(
    error instanceof Error ? error.message : String(error),
  );
}

/**
 * Stops the meeting being recorded, or starts one in a new note as the menu
 * bar does. A recording still starting or finishing is left alone.
 */
export function toggleMeetingRecording() {
  const { live, stop } = listenerStore.getState();
  if (live.status === "active") {
    stop();
    return;
  }
  if (live.status === "finalizing" || live.loading) return;
  void startMeetingInBackground();
}

export function MeetingShortcutLifecycle() {
  const settingsReady = useSettingsReady();
  const shortcut = useConfigValue("meeting_shortcut");
  const released = useDictationStatus(shortcutsReleased);

  if (!settingsReady || !shortcut) return null;
  return (
    <>
      <MeetingShortcutRequests />
      {!released && <MeetingShortcut key={shortcut} shortcut={shortcut} />}
    </>
  );
}

function MeetingShortcutRequests() {
  useMountEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void events.meetingShortcutEvent
      .listen(() => toggleMeetingRecording())
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  });
  return null;
}

// Registered after the shortcuts it gives way to, and released while a
// shortcut recorder listens for keys.
function MeetingShortcut({ shortcut }: { shortcut: string }) {
  useMountEffect(() => {
    let disposed = false;
    registration = registration
      .then(() => waitForDictationCleanup())
      .then(() => waitForPasteLastCleanup())
      .then(() => waitForTypedTextCleanup())
      .then(async () => {
        if (disposed) return;
        const result = await shortcuts.configureMeeting(shortcut);
        if (result.status === "error") throw new Error(result.error);
        useMeetingShortcutStatus.setState({ error: null });
      })
      .catch((error) => {
        if (disposed) return;
        const message = describe(error);
        useMeetingShortcutStatus.setState({ error: message });
        toast.error(message);
      });
    return () => {
      disposed = true;
      useMeetingShortcutStatus.setState({ error: null });
      registration = registration
        .then(async () => {
          const result = await shortcuts.configureMeeting(null);
          if (result.status === "error") throw new Error(result.error);
        })
        .catch((error) =>
          console.error("[meeting-shortcut] unregister", error),
        );
    };
  });
  return null;
}
