import { readText } from "@tauri-apps/plugin-clipboard-manager";

import {
  type ChineseScript,
  commands as dictation,
  type OutputRules,
  type SendPhrase,
  type StopPhrase,
} from "@anlg/plugin-dictation";

import { useConfigValue } from "~/shared/config";

/** The longest signature dictation-core appends, in characters. */
export const MAX_SIGNATURE_LENGTH = 200;

/** One of the Chinese scripts, or null for Chinese as heard. */
export function chineseScript(stored: unknown): ChineseScript | null {
  return stored === "simplified" || stored === "traditional" ? stored : null;
}

/**
 * The signature, clipboard phrase, Chinese script and learned punctuation
 * the person turned on, for dictations in `languages`; null while all are off.
 */
export function useOutputRules(languages: string[]): OutputRules | null {
  const signature = useConfigValue("dictation_signature");
  const signatureText = useConfigValue("dictation_signature_text");
  const clipboard = useConfigValue("dictation_clipboard_phrase");
  const clipboardText = useConfigValue("dictation_clipboard_phrase_text");
  const script = chineseScript(useConfigValue("dictation_chinese_script"));
  const spacing = useConfigValue("dictation_chinese_spacing") === true;
  const learnPunctuation = useConfigValue("dictation_learn_punctuation");
  const habits = useConfigValue("dictation_punctuation_habits");
  const text = signature ? signatureText?.trim() || null : null;
  const chinese = script || spacing ? { script, spacing } : null;
  const punctuation = learnPunctuation === true && habits ? habits : null;
  if (!text && !clipboard && !chinese && !punctuation) return null;
  return {
    signature: text,
    clipboardPhrase: clipboard
      ? { phrase: clipboardText?.trim() || null, languages }
      : null,
    ...(chinese && { chinese }),
    ...(punctuation && { punctuation }),
  };
}

/** The stop phrase while it is on, for dictations in `languages`. */
export function useStopPhrase(languages: string[]): StopPhrase | null {
  const enabled = useConfigValue("dictation_stop_phrase");
  const phrase = useConfigValue("dictation_stop_phrase_text");
  return enabled ? { phrase: phrase?.trim() || null, languages } : null;
}

/** The send phrase while it is on, for dictations in `languages`. */
export function useSendPhrase(languages: string[]): SendPhrase | null {
  const enabled = useConfigValue("dictation_send_phrase");
  const phrase = useConfigValue("dictation_send_phrase_text");
  return enabled ? { phrase: phrase?.trim() || null, languages } : null;
}

/**
 * A dictation's text with its clipboard phrase replaced by the clipboard's
 * text and its signature appended. The clipboard is read only when the
 * phrase was said, before the dictation itself goes through the clipboard.
 */
export async function finishDictationOutput(
  text: string,
  rules: OutputRules | null,
  readClipboard: () => Promise<string> = readText,
): Promise<string> {
  if (!rules) return text;
  const clipboard = (await dictation.dictationOutputWantsClipboard(text, rules))
    ? await readClipboard().catch(() => null)
    : null;
  return dictation.finishDictationOutput(text, rules, clipboard);
}
