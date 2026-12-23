import { t } from "@lingui/core/macro";

import { commands as windowsCommands } from "@anlg/plugin-windows";
import { toast } from "@anlg/ui/components/ui/toast";

import { prepareCodingAgent } from "./terminals";

import { type DictationPrint, useDictationStatus } from "~/dictation/state";

let speaking: DictationPrint | null = null;

/**
 * Starts listening to a task for a coding agent, or stops. The words then
 * wait in the coding agent page, where the person corrects them and runs
 * them: nothing runs from speech alone.
 */
export function toggleSpokenTask() {
  const { control, capturing } = useDictationStatus.getState();
  if (!control) return;
  if (speaking) {
    void control.run("stop");
    return;
  }
  if (capturing) {
    toast.info(t`Finish dictating before you speak a task.`);
    return;
  }
  const print: DictationPrint = {
    settle: (result) => {
      if (speaking === print) speaking = null;
      if (result.type === "failed") {
        if (result.code !== "cancelled") toast.error(result.message);
        return;
      }
      prepareCodingAgent({ task: result.text });
      void windowsCommands.windowShow({ type: "main" });
    },
  };
  speaking = print;
  void control.run("start", print).then((started) => {
    if (!started && speaking === print) speaking = null;
  });
}
