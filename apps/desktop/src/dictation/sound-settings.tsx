import { commands as sfx } from "@anlg/plugin-sfx";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { CUSTOM_SOUND_CUES, parseCustomSounds } from "./sounds";

import { useConfigValue } from "~/shared/config";

/**
 * Hands the sound settings the cues play with to the sound player: where
 * they play, and the person's own files for the Custom set. A change of
 * either applies it again.
 */
export function SoundSettings() {
  const output = useConfigValue("dictation_sound_output");
  const custom = useConfigValue("dictation_custom_sounds");
  return (
    <ApplySoundSettings
      key={`${output}\n${custom}`}
      output={output}
      custom={custom}
    />
  );
}

function ApplySoundSettings({
  output,
  custom,
}: {
  output: string;
  custom: string;
}) {
  useMountEffect(() => {
    void sfx.setCueOutput(output.trim() || null).catch(console.error);
    const sounds = parseCustomSounds(custom);
    for (const cue of CUSTOM_SOUND_CUES)
      void sfx
        .setCustomCueSound(cue, sounds[cue] ?? null)
        .then((result) => {
          if (result.status === "error")
            console.error(`[dictation] custom ${cue} sound`, result.error);
        })
        .catch(console.error);
  });
  return null;
}
