import { useEffect } from "react";

import { commands as dictationCommands } from "@anlg/plugin-dictation";

import { isMainWebviewWindow } from "./window-control";

import { executeTransaction } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import { useConfigValue } from "~/shared/config";
import { id as newId } from "~/shared/utils";
import type { ListenerStore } from "~/store/zustand/listener";

export const APP_LOG_POLL_MS = 5_000;
// Glances at another app shorter than this are left out of the log.
export const APP_LOG_MIN_MS = 3_000;

export type AppLogApp = { name: string; id: string | null; title?: string };

export type AppLogEntry = {
  app_name: string;
  app_id: string;
  window_title: string;
  started_at: string;
  ended_at: string;
};

const sameApp = (a: AppLogApp, b: AppLogApp) =>
  (a.id ?? a.name) === (b.id ?? b.name) && (a.title ?? "") === (b.title ?? "");

/**
 * Turns samples of the app in front into stretches: each change closes the
 * stretch before it, and `flush` closes the last one when recording stops.
 * Stretches shorter than APP_LOG_MIN_MS are dropped.
 */
export function createAppLogTracker() {
  let current: { app: AppLogApp; since: number; last: number } | null = null;

  const close = (until: number): AppLogEntry[] => {
    if (!current) return [];
    const { app, since } = current;
    current = null;
    if (until - since < APP_LOG_MIN_MS) return [];
    return [
      {
        app_name: app.name,
        app_id: app.id ?? "",
        window_title: app.title ?? "",
        started_at: new Date(since).toISOString(),
        ended_at: new Date(until).toISOString(),
      },
    ];
  };

  return {
    sample(app: AppLogApp | null, now: number): AppLogEntry[] {
      if (current && app && sameApp(current.app, app)) {
        current.last = now;
        return [];
      }
      const done = close(now);
      if (app) current = { app, since: now, last: now };
      return done;
    },
    flush(now: number): AppLogEntry[] {
      return close(now);
    },
  };
}

function saveEntries(sessionId: string, entries: AppLogEntry[]) {
  if (entries.length === 0) return;
  void enqueueDatabaseWrite(`session:${sessionId}`, () =>
    executeTransaction(
      entries.map((entry) => ({
        sql: `
          INSERT INTO session_app_log
            (id, session_id, app_name, app_id, window_title, started_at, ended_at)
          VALUES (?, ?, ?, ?, ?, ?, ?)
        `,
        params: [
          newId(),
          sessionId,
          entry.app_name,
          entry.app_id,
          entry.window_title,
          entry.started_at,
          entry.ended_at,
        ],
      })),
    ),
  ).catch((error) => {
    console.error("[app-log] failed to save", error);
  });
}

/**
 * While a meeting records, notes which app is in front every few seconds
 * when the app log is on in Settings. Off by default; nothing leaves the
 * device.
 */
export function useMeetingAppLog(store: ListenerStore) {
  const enabled = useConfigValue("meeting_app_log");

  useEffect(() => {
    if (!enabled || !isMainWebviewWindow()) {
      return;
    }
    const tracker = createAppLogTracker();
    let sessionId: string | null = null;
    let cancelled = false;

    const tick = async () => {
      const live = store.getState().live;
      const recording =
        live.status === "active" && !live.paused && live.sessionId
          ? live.sessionId
          : null;
      if (sessionId && recording !== sessionId) {
        saveEntries(sessionId, tracker.flush(Date.now()));
        sessionId = null;
      }
      if (!recording) return;
      sessionId = recording;
      const result = await dictationCommands.frontmostApp();
      if (cancelled || sessionId !== recording) return;
      const app = result.status === "ok" ? result.data : null;
      saveEntries(recording, tracker.sample(app, Date.now()));
    };

    const run = () => {
      void tick().catch((error) => {
        console.error("[app-log] sample failed", error);
      });
    };
    run();
    const interval = setInterval(run, APP_LOG_POLL_MS);
    return () => {
      cancelled = true;
      clearInterval(interval);
      if (sessionId) saveEntries(sessionId, tracker.flush(Date.now()));
    };
  }, [enabled, store]);
}
