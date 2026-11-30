import { commands as dictation } from "@anlg/plugin-dictation";
import { events } from "@anlg/plugin-tray";
import { commands as windowsCommands } from "@anlg/plugin-windows";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import {
  draftTermFromSelection,
  requestDictionaryDraft,
} from "~/settings/dictionary/draft";
import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue } from "~/shared/config";
import { useTabs } from "~/store/zustand/tabs";

/**
 * The tray's Add to Dictionary…: the Dictionary opens with the text selected
 * in the app in front, when it can be read, in a new term's field. The read
 * comes first, before the window takes focus from that app.
 */
export async function addToDictionaryFromSelection() {
  let term = "";
  try {
    const exclusions = resolveConfigValue(
      "dictation_context_exclusions",
      await getStoredSettingValues(),
    );
    const field = await dictation.readDictationField({
      operationId: crypto.randomUUID(),
      context: false,
      selection: true,
      exclusions,
    });
    term = draftTermFromSelection(field.selection);
  } catch (error) {
    console.error("[dictionary] selection was not read", error);
  }
  await windowsCommands.windowShow({ type: "main" });
  useTabs
    .getState()
    .openNew({ type: "settings", state: { tab: "dictionary" } });
  requestDictionaryDraft(term);
}

export function AddToDictionaryLifecycle() {
  useMountEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void events.addToDictionaryEvent
      .listen(() => void addToDictionaryFromSelection())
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
