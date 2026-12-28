import { z } from "zod";

import { setWebviewState } from "~/shared/webview-state";
import type { Tab, TabInput } from "~/store/zustand/tabs";

const STORAGE_KEY = "librelog.last-screen";

const inputSchema = z
  .object({ type: z.string() })
  .passthrough()
  .transform((value) => value as unknown as TabInput);

// Places the app opens for a task of its own, not where someone was.
const PASSING: readonly Tab["type"][] = [
  "settings",
  "onboarding",
  "empty",
  "edit",
];

export function saveLastScreen(tab: Tab | null) {
  if (!tab || PASSING.includes(tab.type)) return;
  const { active, slotId, pinned, returnToSlotId, returnToTabId, ...input } =
    tab;
  try {
    setWebviewState(STORAGE_KEY, JSON.stringify(input));
  } catch (error) {
    console.error("Failed to save the last screen", error);
  }
}

export function readLastScreen(): TabInput | null {
  try {
    return (
      inputSchema.safeParse(
        JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "null"),
      ).data ?? null
    );
  } catch {
    return null;
  }
}
