import type { SendAfterInsert } from "@anlg/plugin-dictation";

import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValues } from "~/shared/config";

/**
 * Where Return is pressed after a dictation, read as it is inserted: in any
 * app when Return, pressed with the shortcut that finished it, `asked` for
 * that; otherwise where "Send after pasting" says, null when it is off, or
 * limited to apps and none are listed.
 */
export async function sendAfterInsert(
  asked: boolean,
): Promise<SendAfterInsert | null> {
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
  if (asked || mode === "all") return { apps: [], key };
  if (mode === "apps" && apps.length > 0) return { apps, key };
  return null;
}
