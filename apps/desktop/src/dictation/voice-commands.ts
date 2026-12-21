import { t } from "@lingui/core/macro";

import {
  commands as dictation,
  type VoiceCommand,
} from "@anlg/plugin-dictation";
import { toast } from "@anlg/ui/components/ui/toast";

import { localizeExternalMessage } from "~/i18n/external-messages";

/** The spoken command `text` is, while voice commands are on; null for text. */
export async function readVoiceCommand(
  text: string,
  word: string,
): Promise<VoiceCommand | null> {
  try {
    return await dictation.parseVoiceCommand(text, word.trim() || null);
  } catch (error) {
    console.error("[dictation] voice command", error);
    return null;
  }
}

async function run(command: VoiceCommand) {
  const result = await dictation.runVoiceCommand(command);
  if (result.status === "error")
    toast.error(localizeExternalMessage(result.error));
}

/**
 * Runs `command`: scrolling and going back at once, and opening an app only
 * once the person confirms it, so a misheard name opens nothing.
 */
export function runVoiceCommand(command: VoiceCommand) {
  if (command.type !== "open") return run(command);
  const { app } = command;
  toast(t`Open ${app}?`, {
    action: { label: t`Open`, onClick: () => void run(command) },
  });
  return Promise.resolve();
}
