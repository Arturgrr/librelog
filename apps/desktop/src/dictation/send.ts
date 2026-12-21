import type { SendAfterInsert } from "@anlg/plugin-dictation";

import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValues } from "~/shared/config";

/**
 * Where "Send after pasting" presses Return after a dictation, read as it is
 * inserted; null when it is off, or limited to apps and none are listed.
 */
export async function sendAfterInsert(): Promise<SendAfterInsert | null> {
  const {
    dictation_send_after_paste: mode,
    dictation_send_after_paste_apps: apps,
    dictation_send_key: storedKey,
  } = resolveConfigValues(
    [
      "dictation_send_after_paste",
      "dictation_send_after_paste_apps",
      "dictation_send_key",
    ],
    await getStoredSettingValues(),
  );
  const key = storedKey === "modifiedReturn" ? "modifiedReturn" : "return";
  if (mode === "all") return { apps: [], key };
  if (mode === "apps" && apps.length > 0) return { apps, key };
  return null;
}
