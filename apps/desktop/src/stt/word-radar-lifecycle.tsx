import { t } from "@lingui/core/macro";
import { useEffect, useRef } from "react";

import { commands as notificationCommands } from "@anlg/plugin-notification";

import {
  parseWordRadarTerms,
  WordRadar,
  type WordRadarHit,
} from "./word-radar";

import { isAppContentLocked } from "~/lock/store";
import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue, useConfigValue } from "~/shared/config";
import { listenerStore } from "~/store/zustand/listener/instance";

const WORD_RADAR_NOTIFICATION_TIMEOUT_SECONDS = 10;
const QUOTE_MAX = 140;

/**
 * Alerts when someone on the other side of a recording meeting says one of
 * the watched words in Settings. Nothing runs while the list is empty.
 */
export function WordRadarLifecycle() {
  const json = useConfigValue("meeting_word_radar");
  const terms = useRef<string[]>([]);
  terms.current = parseWordRadarTerms(json);

  useEffect(() => {
    const radar = new WordRadar();
    return listenerStore.subscribe((state, previous) => {
      if (terms.current.length === 0) return;
      const sessionId = state.live.sessionId;
      if (!sessionId || state.live.status !== "active") return;
      if (state.liveSegments === previous.liveSegments) return;
      const hits = radar.scan(
        sessionId,
        state.liveSegments,
        terms.current,
        Date.now(),
      );
      for (const hit of hits) void notify(sessionId, hit);
    });
  }, []);

  return null;
}

async function notify(sessionId: string, hit: WordRadarHit) {
  const stored = await getStoredSettingValues();
  if (resolveConfigValue("notification_disabled", stored)) return;
  // A locked app keeps what was said out of notifications.
  const quote = isAppContentLocked(resolveConfigValue("lock_app", stored))
    ? undefined
    : hit.text.length > QUOTE_MAX
      ? `${hit.text.slice(0, QUOTE_MAX)}…`
      : hit.text;
  const term = hit.term;
  try {
    await notificationCommands.showNotification({
      key: `word-radar:${sessionId}:${crypto.randomUUID()}`,
      title: t`"${term}" was said in the meeting`,
      message: quote ?? t`Someone in the call said a word you watch for.`,
      timeout: { secs: WORD_RADAR_NOTIFICATION_TIMEOUT_SECONDS, nanos: 0 },
      source: { type: "session", session_id: sessionId },
      start_time: null,
      participants: null,
      event_details: null,
      action_label: t`Open Librelog`,
      action: null,
      action_menu: null,
      action_variant: null,
      options: null,
      footer: null,
      icon: null,
    });
  } catch (error) {
    console.error("word_radar_notification_failed", error);
  }
}
