import { t } from "@lingui/core/macro";

import { commands as dictation } from "@anlg/plugin-dictation";
import { toast } from "@anlg/ui/components/ui/toast";

/**
 * Whether a dictation error is the microphone failing to open, which on
 * macOS is often coreaudiod no longer answering after a device switch.
 */
export function isMicrophoneOpenFailure(message: string) {
  return message.trim().startsWith("microphone capture failed: ");
}

/**
 * Restarts macOS's audio service, which asks for an administrator's
 * password, and says how it went. Resolves true once it restarted.
 */
export async function restartMacAudio() {
  let result: Awaited<ReturnType<typeof dictation.restartCoreAudio>>;
  try {
    result = await dictation.restartCoreAudio();
  } catch (error) {
    result = { status: "error", error: String(error) };
  }
  if (result.status === "error") {
    toast.error(t`Couldn't restart the audio service: ${result.error}`);
    return false;
  }
  if (result.data === "cancelled") return false;
  toast.success(t`The audio service restarted. Try the microphone again.`);
  return true;
}

/** The toast action that offers the restart, for an error on macOS. */
export function restartMacAudioAction() {
  return {
    label: t`Restart audio`,
    onClick: () => void restartMacAudio(),
  };
}
