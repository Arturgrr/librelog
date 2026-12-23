import { platform } from "@tauri-apps/plugin-os";

import { commands as sfx } from "@anlg/plugin-sfx";

import { getBaseLanguageCode } from "~/settings/general/language";

/** Reads aloud with the voices of the system, on this computer. */
export type Speaker = {
  /** Resolves once it was read, or cut short by `hush`. */
  say: (text: string, language: string) => Promise<void>;
  hush: () => void;
};

/** WebView2 and WebKit list their voices a moment after they are asked. */
const VOICES_WAIT_MS = 1_500;

/** The voice that reads `language`: never one that sends the text online. */
export function pickVoice(
  voices: readonly SpeechSynthesisVoice[],
  language: string,
): SpeechSynthesisVoice | null {
  const local = voices.filter((voice) => voice.localService);
  const wanted = language.toLowerCase().replace("_", "-");
  const base = getBaseLanguageCode(language);
  const matches = local.filter(
    (voice) => getBaseLanguageCode(voice.lang.replace("_", "-")) === base,
  );
  return (
    matches.find(
      (voice) => voice.lang.toLowerCase().replace("_", "-") === wanted,
    ) ??
    matches.find((voice) => voice.default) ??
    matches[0] ??
    local.find((voice) => voice.default) ??
    local[0] ??
    null
  );
}

/** Null where the system has no voice of its own. */
export async function systemSpeaker(): Promise<Speaker | null> {
  if (platform() === "linux") {
    if (!(await sfx.canSpeak())) return null;
    return {
      say: async (text, language) => {
        const result = await sfx.speak(text, getBaseLanguageCode(language));
        if (result.status === "error") throw new Error(result.error);
      },
      hush: () => void sfx.stopSpeaking().catch(console.error),
    };
  }
  const synthesis = window.speechSynthesis as SpeechSynthesis | undefined;
  if (!synthesis || !(await hasVoices(synthesis))) return null;
  // Kept while it is read: WebKit drops the events of a collected one.
  let current: SpeechSynthesisUtterance | null = null;
  return {
    say: (text, language) =>
      new Promise((resolve, reject) => {
        const utterance = new SpeechSynthesisUtterance(text);
        const voice = pickVoice(synthesis.getVoices(), language);
        if (!voice) {
          reject(new Error("No voice is installed on this computer."));
          return;
        }
        utterance.voice = voice;
        utterance.lang = voice.lang;
        utterance.onend = () => resolve();
        utterance.onerror = ({ error }) =>
          error === "canceled" || error === "interrupted"
            ? resolve()
            : reject(new Error(error));
        current = utterance;
        synthesis.speak(current);
      }),
    hush: () => {
      current = null;
      synthesis.cancel();
    },
  };
}

async function hasVoices(synthesis: SpeechSynthesis) {
  const local = () => synthesis.getVoices().some((voice) => voice.localService);
  const until = Date.now() + VOICES_WAIT_MS;
  while (!local() && Date.now() < until)
    await new Promise((resolve) => setTimeout(resolve, 100));
  return local();
}
