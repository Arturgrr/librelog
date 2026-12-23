import {
  commands as transcription,
  type VirtualMicrophoneConfig,
} from "@anlg/plugin-transcription";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useSettingsReady } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";

/** Serves "Librelog Microphone" while the voice filter is on. */
export function VirtualMicrophoneLifecycle() {
  const settingsReady = useSettingsReady();
  const enabled = useConfigValue("voice_filter_enabled");
  const mode = useConfigValue("voice_filter_mode");
  const device = useConfigValue("microphone_device") || null;
  if (!settingsReady) return null;
  const config = { enabled, mode, device };
  return <Configure key={JSON.stringify(config)} config={config} />;
}

function Configure({ config }: { config: VirtualMicrophoneConfig }) {
  useMountEffect(() => {
    void transcription.configureVirtualMicrophone(config).catch(console.error);
  });
  return null;
}
