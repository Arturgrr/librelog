import { i18n } from "@lingui/core";
import { t } from "@lingui/core/macro";

import { commands as dictation } from "@anlg/plugin-dictation";
import { commands as notificationCommands } from "@anlg/plugin-notification";

import { useActiveDictationPreset } from "./presets";
import { useSpokenLanguageDetected } from "./refine";

import {
  getBaseLanguageCode,
  getBaseLanguageDisplayName,
} from "~/settings/general/language";
import { getStoredSettingValues, setSettingValue } from "~/settings/queries";
import { resolveConfigValue, useConfigValue } from "~/shared/config";
import { getTranscriptionLanguages } from "~/stt/capabilities";

const NOTIFICATION_KEY_PREFIX = "dictation-language:";

// Offered once per language until the app restarts, even when ignored.
const offered = new Set<string>();

/** The language most of a dictation's words were heard in, as the model reported it. */
export function reportedLanguage(
  words: readonly { metadata?: { language?: string | null } | null }[],
): string | null {
  const counts = new Map<string, number>();
  for (const word of words) {
    const language = word.metadata?.language;
    if (language) counts.set(language, (counts.get(language) ?? 0) + 1);
  }
  let best: string | null = null;
  for (const [language, count] of counts) {
    if (!best || count > (counts.get(best) ?? 0)) best = language;
  }
  return best;
}

/**
 * The language to offer for the next dictations: the one this dictation was
 * heard in, unless it is the chosen one or the person said no to it before.
 */
export function languageToOffer({
  chosen,
  heard,
  dismissed,
}: {
  chosen: string;
  heard: string | null;
  dismissed: readonly string[];
}): string | null {
  const base = heard ? getBaseLanguageCode(heard) : "";
  if (!heard || !base || base === getBaseLanguageCode(chosen)) return null;
  if (dismissed.some((language) => getBaseLanguageCode(language) === base))
    return null;
  return heard;
}

/**
 * Offers to switch dictation to the language a dictation was heard in when
 * it was not the chosen one. It never switches by itself: the person does,
 * from the notification, or closes it and is not asked about that language
 * again.
 */
export function useLanguageSuggestion() {
  const on = useConfigValue("dictation_language_suggestions");
  const preset = useActiveDictationPreset();
  const pinned = useConfigValue("dictation_language");
  const auto = useSpokenLanguageDetected();
  const main = useConfigValue("ai_language");
  const spoken = useConfigValue("spoken_languages");
  const dismissed = useConfigValue("dictation_language_dismissed");
  const notificationsOff = useConfigValue("notification_disabled");
  return (text: string, reported: string | null) => {
    // A preset chose its language on purpose; detection with nothing chosen
    // has no wrong language to correct.
    if (!on || notificationsOff || preset || (auto && !pinned) || !text.trim())
      return;
    const candidates = [
      ...new Set([
        ...(pinned ? [pinned] : []),
        ...getTranscriptionLanguages(main, spoken),
      ]),
    ];
    const chosen = candidates[0];
    if (!chosen) return;
    const heard: Promise<string | null> = reported
      ? Promise.resolve(
          candidates.find(
            (language) =>
              getBaseLanguageCode(language) === getBaseLanguageCode(reported),
          ) ?? reported,
        )
      : candidates.length > 1
        ? dictation.detectDictationLanguage(text, candidates)
        : Promise.resolve(null);
    void heard
      .then((heard) => {
        const language = languageToOffer({
          chosen,
          heard,
          dismissed: [...dismissed, ...offered],
        });
        if (language) offer(language);
      })
      .catch(console.error);
  };
}

function offer(language: string) {
  offered.add(language);
  const name = getBaseLanguageDisplayName(language, i18n.locale);
  void notificationCommands
    .showNotification({
      key: `${NOTIFICATION_KEY_PREFIX}${language}`,
      title: t`Speaking another language?`,
      message: t`Your last dictation sounded like ${name}.`,
      timeout: null,
      source: null,
      start_time: null,
      participants: null,
      event_details: null,
      action_label: t`Dictate in ${name}`,
      action: null,
      action_menu: null,
      action_variant: null,
      options: null,
      footer: null,
      icon: null,
    })
    .catch((error) =>
      console.error("[dictation] failed to suggest a language", error),
    );
}

/** Switches dictation's language, or remembers it was turned down. */
export function handleLanguageSuggestionNotification(
  type: string,
  key: string,
): boolean {
  if (!key.startsWith(NOTIFICATION_KEY_PREFIX)) return false;
  const language = key.slice(NOTIFICATION_KEY_PREFIX.length);
  if (type === "notification_accept") {
    void setSettingValue("dictation_language", language).catch(console.error);
  } else if (type === "notification_dismiss") {
    void getStoredSettingValues()
      .then((stored) => {
        const dismissed = resolveConfigValue(
          "dictation_language_dismissed",
          stored,
        );
        if (dismissed.includes(language)) return;
        return setSettingValue(
          "dictation_language_dismissed",
          JSON.stringify([...dismissed, language]),
        );
      })
      .catch(console.error);
  }
  return true;
}
