import { annotateSupported } from "~/annotate/system";
import { useConfigValue } from "~/shared/config";

/** The replay and the screen memory work wherever Annotate does. */
export function screenHistoryAvailable() {
  return annotateSupported();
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
