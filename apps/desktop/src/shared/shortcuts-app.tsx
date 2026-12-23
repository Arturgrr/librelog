import { t } from "@lingui/core/macro";
import { Channel } from "@tauri-apps/api/core";
import { platform } from "@tauri-apps/plugin-os";

import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { getLastDictation } from "~/dictation/paste-last";
import { useDictationStatus } from "~/dictation/state";
import { useSettingsReady } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import { startMeetingInBackground } from "~/shared/useNewNote";
import { listenerStore } from "~/store/zustand/listener/instance";
import {
  commands,
  type ShortcutsAction,
  type ShortcutsActionKind,
} from "~/types/tauri.gen";

// macOS gives up on an action after about 30 seconds.
const LAST_DICTATION_WAIT_MS = 25_000;
const READY_WAIT_MS = 10_000;
const CHECK_MS = 100;

async function waitUntil(done: () => boolean, limit: number) {
  const deadline = Date.now() + limit;
  while (!done()) {
    if (Date.now() > deadline) return false;
    await new Promise((resolve) => setTimeout(resolve, CHECK_MS));
  }
  return true;
}

/** Does what an action of the Shortcuts app asks; returns the text it gives. */
export async function runShortcutsAction(
  kind: ShortcutsActionKind,
  dictationEnabled: boolean,
): Promise<string> {
  const { live, stop } = listenerStore.getState();
  switch (kind) {
    case "start_dictation": {
      // An app that just started for this gets its dictation ready first.
      const ready =
        dictationEnabled &&
        (await waitUntil(
          () => useDictationStatus.getState().control !== null,
          READY_WAIT_MS,
        ));
      if (!ready) throw new Error(t`Turn on dictation in Librelog first.`);
      void useDictationStatus.getState().control?.run("start");
      return "";
    }
    case "stop_dictation":
      void useDictationStatus.getState().control?.run("stop");
      return "";
    case "start_meeting":
      if (live.status === "finalizing")
        throw new Error(t`The last meeting is still being saved.`);
      if (live.status !== "active" && !live.loading)
        await startMeetingInBackground();
      return "";
    case "stop_meeting":
      if (live.status === "active") stop();
      return "";
    case "last_dictation": {
      const finished = await waitUntil(() => {
        const { capturing, pending } = useDictationStatus.getState();
        return capturing || pending === 0;
      }, LAST_DICTATION_WAIT_MS);
      if (!finished)
        throw new Error(t`Your last dictation is still being transcribed.`);
      const text = await getLastDictation();
      if (!text) throw new Error(t`There's no dictation yet.`);
      return text;
    }
  }
}

/** Answers Librelog's actions in the macOS Shortcuts app. */
export function ShortcutsAppLifecycle() {
  const settingsReady = useSettingsReady();
  const enabled = useConfigValue("dictation_enabled");
  if (platform() !== "macos" || !settingsReady) return null;
  return <ShortcutsActions key={String(enabled)} dictationEnabled={enabled} />;
}

function ShortcutsActions({ dictationEnabled }: { dictationEnabled: boolean }) {
  useMountEffect(() => {
    const actions = new Channel<ShortcutsAction>();
    actions.onmessage = ({ id, kind }) =>
      void runShortcutsAction(kind, dictationEnabled)
        .then((text) => commands.answerShortcutsAction(id, text, null))
        .catch((error: unknown) =>
          commands.answerShortcutsAction(
            id,
            "",
            error instanceof Error ? error.message : String(error),
          ),
        )
        .catch(console.error);
    void commands.listenForShortcutsActions(actions).catch(console.error);
  });
  return null;
}
