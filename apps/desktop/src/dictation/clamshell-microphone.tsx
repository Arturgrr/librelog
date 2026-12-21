import { commands as dictation } from "@anlg/plugin-dictation";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useConfigValue } from "~/shared/config";

/**
 * Hands dictation the microphone it records from while a laptop's lid is
 * closed; a change hands it again.
 */
export function ClamshellMicrophone() {
  const device = useConfigValue("dictation_clamshell_microphone");
  return <ApplyClamshellMicrophone key={device} device={device} />;
}

function ApplyClamshellMicrophone({ device }: { device: string }) {
  useMountEffect(() => {
    void dictation.setClamshellMicrophone(device || null).catch(console.error);
  });
  return null;
}
