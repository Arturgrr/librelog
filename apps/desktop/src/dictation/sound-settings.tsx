import { commands as dictation } from "@anlg/plugin-dictation";
import { commands as sfx } from "@anlg/plugin-sfx";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { CUSTOM_SOUND_CUES, parseCustomSounds } from "./sounds";

import { useConfigValue } from "~/shared/config";

/**
 * Hands the sound settings the cues play with to the sound player: where
 * they play, and the person's own files for the Custom set; and the speech
 * detector's tuning to dictation. A change applies it again.
 */
export function SoundSettings() {
  const output = useConfigValue("dictation_sound_output");
  const custom = useConfigValue("dictation_custom_sounds");
  const threshold = useConfigValue("dictation_vad_threshold");
  const silence = useConfigValue("dictation_vad_min_silence_ms");
  return (
    <>
      <ApplySoundSettings
        key={`${output}\n${custom}`}
        output={output}
        custom={custom}
      />
      <ApplyVadTuning
        key={`${threshold}:${silence}`}
        threshold={threshold}
        silence={silence}
      />
    </>
  );
}

/** Hands the speech detector its tuning from Settings. */
function ApplyVadTuning({
  threshold,
  silence,
}: {
  threshold: number;
  silence: number;
}) {
  useMountEffect(() => {
    void dictation
      .setVadTuning(threshold, Math.round(silence))
      .catch(console.error);
  });
  return null;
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
