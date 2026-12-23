import { annotateAvailable } from "~/annotate/system";
import { useConfigValue } from "~/shared/config";

/** The replay and the screen memory work wherever Annotate does. */
export function screenHistoryAvailable() {
  return annotateAvailable();
}

/** Their bound shortcuts while on, which the others must not reuse. */
export function useScreenHistoryShortcuts(): string[] {
  const replayOn = useConfigValue("replay_enabled");
  const replay = useConfigValue("replay_shortcut");
  const memoryOn = useConfigValue("screen_memory_enabled");
  const memory = useConfigValue("screen_memory_shortcut");
  if (!screenHistoryAvailable()) return [];
  return [replayOn ? replay : "", memoryOn ? memory : ""].filter(Boolean);
}

export function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/** Everything kept out: dictation's list and the screen history's own. */
export function useScreenHistoryExclusions() {
  const dictation = useConfigValue("dictation_context_exclusions");
  const own = useConfigValue("screen_history_exclusions");
  // A list that can't be read keeps nothing out, so nothing may run.
  if (!dictation || !own) return null;
  return {
    apps: [...new Set([...dictation.apps, ...own.apps])],
    websites: [...new Set([...dictation.websites, ...own.websites])],
  };
}
