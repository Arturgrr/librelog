import { commands } from "@anlg/plugin-server";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { loadNoteSpace } from "./queries";
import { releaseRestedNotes } from "./sending";

import { listenerStore } from "~/store/zustand/listener/instance";

const CHECK_EVERY_MS = 60_000;

/**
 * Keeps a company's note on this computer while it is recorded, and lets it
 * go once the recording ended and nobody has touched it for a while.
 */
export function NoteSendingLifecycle() {
  useMountEffect(() => {
    let recording: string | null = null;
    const unsubscribe = listenerStore.subscribe(({ live }) => {
      const current = live.status === "active" ? live.sessionId : null;
      if (current === recording) return;
      recording = current;
      if (current) void hold(current);
    });

    let running = false;
    const check = async () => {
      if (running) return;
      running = true;
      await releaseRestedNotes().catch((error: unknown) =>
        console.error("[spaces] failed to release notes", error),
      );
      running = false;
    };
    const timer = setInterval(() => void check(), CHECK_EVERY_MS);
    return () => {
      unsubscribe();
      clearInterval(timer);
    };
  });
  return null;
}

async function hold(sessionId: string) {
  try {
    if (!(await loadNoteSpace(sessionId)).spaceId) return;
    const held = await commands.holdNote(sessionId, true);
    if (held.status === "error") throw new Error(held.error);
  } catch (error) {
    console.error("[spaces] failed to hold the note", error);
  }
}
