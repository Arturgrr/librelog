import { useLingui } from "@lingui/react/macro";
import { useRef } from "react";

import { commands as opener } from "@anlg/plugin-opener2";
import {
  commands as screenHistory,
  events as screenHistoryEvents,
} from "@anlg/plugin-screen-history";
import { commands as shortcuts, events } from "@anlg/plugin-shortcut";
import { commands as tray, type TrayScreenHistory } from "@anlg/plugin-tray";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { writeRecap, yesterday } from "./recap";
import { runs, useScreenHistoryStatus } from "./state";
import {
  screenHistoryAvailable,
  unwrap,
  useScreenHistoryExclusions,
} from "./system";

import { useChosenLanguageModel } from "~/ai/hooks";
import { annotateVideo } from "~/annotate/lifecycle";
import { annotateOnMac } from "~/annotate/system";
import { chainRegistration } from "~/capture/registration";
import { shortcutsReleased, useDictationStatus } from "~/dictation/state";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { useSettingsReady } from "~/settings/queries";
import { useConfigValue, useConfigValues } from "~/shared/config";

const RECAP_EVERY_MS = 30 * 60 * 1000;

function describe(error: unknown) {
  return localizeExternalMessage(
    error instanceof Error ? error.message : String(error),
  );
}

export async function pauseScreenMemory(paused: boolean) {
  unwrap(await screenHistory.setMemoryPaused(paused));
}

/** Runs the replay and the screen memory as Settings says. */
export function ScreenHistoryLifecycle() {
  const settingsReady = useSettingsReady();
  if (!settingsReady || !screenHistoryAvailable()) return null;
  return <ScreenHistory />;
}

function ScreenHistory() {
  const { t } = useLingui();
  const values = useConfigValues([
    "replay_enabled",
    "replay_shortcut",
    "screen_memory_enabled",
    "screen_memory_shortcut",
    "screen_memory_any_browser",
    "screen_memory_keep_days",
    "screen_memory_max_mb",
    "screen_memory_daily_recap",
    "privacy_mode",
    "ai_language",
    "spoken_languages",
    "annotate_enabled",
  ] as const);
  const exclusions = useScreenHistoryExclusions();
  const released = useDictationStatus(shortcutsReleased);
  const status = useScreenHistoryStatus((state) => state.status);
  const may = exclusions !== null && !values.privacy_mode;
  const kept = exclusions ?? { apps: [], websites: [] };

  const save = async () => {
    try {
      const path = unwrap(await screenHistory.saveReplay());
      const show = {
        label: annotateOnMac() ? t`Show in Finder` : t`Show in folder`,
        onClick: () =>
          void opener
            .revealItemInDir(path)
            .then(unwrap)
            .catch((error: unknown) => toast.error(describe(error))),
      };
      const annotate = {
        label: t`Turn into an annotation`,
        onClick: () =>
          void annotateVideo({ path, clicks: [] }).catch((error: unknown) =>
            toast.error(describe(error)),
          ),
      };
      toast.success(t`Replay saved`, {
        duration: 8_000,
        action: values.annotate_enabled ? annotate : show,
        secondaryAction: values.annotate_enabled ? show : undefined,
      });
    } catch (error) {
      toast.error(describe(error));
    }
  };
  const live = useRef({ save });
  live.current = { save };

  useMountEffect(() => {
    let disposed = false;
    const unlisteners: (() => void)[] = [];
    const keep = (stop: () => void) =>
      disposed ? stop() : unlisteners.push(stop);
    void screenHistoryEvents.historyChanged
      .listen(({ payload }) =>
        useScreenHistoryStatus.setState({ status: payload }),
      )
      .then(keep)
      // What it did before this window listened, as after a reload.
      .then(() => screenHistory.status())
      .then((result) => {
        if (!disposed)
          useScreenHistoryStatus.setState({ status: unwrap(result) });
      })
      .catch((error) => console.error("[screen history] status", error));
    void events.captureShortcutEvent
      .listen(({ payload }) => {
        if (useDictationStatus.getState().capturingShortcut) return;
        if (payload.action === "replay") void live.current.save();
        if (payload.action === "memory") {
          const memory = useScreenHistoryStatus.getState().status?.memory;
          if (memory) {
            void pauseScreenMemory(!memory.paused).catch((error: unknown) =>
              toast.error(describe(error)),
            );
          }
        }
      })
      .then(keep);
    return () => {
      disposed = true;
      for (const stop of unlisteners) stop();
    };
  });

  const replay = { enabled: values.replay_enabled && may, exclusions: kept };
  const memory = {
    enabled: values.screen_memory_enabled && may,
    exclusions: kept,
    anyBrowser: values.screen_memory_any_browser,
    languages: [
      ...new Set([values.ai_language ?? "en", ...values.spoken_languages]),
    ].filter(Boolean),
    keepDays: values.screen_memory_keep_days,
    mostMb: values.screen_memory_max_mb,
  };
  const keys = {
    replay: values.replay_enabled ? values.replay_shortcut || null : null,
    memory: values.screen_memory_enabled
      ? values.screen_memory_shortcut || null
      : null,
  };
  const memoryOn = status !== null && runs(status.memory.phase);
  const replayOn = status !== null && runs(status.replay.phase);
  const shown: TrayScreenHistory = {
    tooltip: memoryOn
      ? status.memory.phase === "on"
        ? t`Screen memory is on`
        : t`Screen memory is paused`
      : replayOn
        ? t`Replay is on`
        : null,
    replay: replayOn ? t`Save the Last 15 Seconds` : null,
    memory: memoryOn
      ? status.memory.paused
        ? t`Resume Screen Memory`
        : t`Pause Screen Memory`
      : null,
  };

  return (
    <>
      <Run
        key={`replay ${JSON.stringify(replay)}`}
        run={() => screenHistory.configureReplay(replay).then(unwrap)}
      />
      <Run
        key={`memory ${JSON.stringify(memory)}`}
        run={() => screenHistory.configureMemory(memory).then(unwrap)}
      />
      <Run
        key={`tray ${JSON.stringify(shown)}`}
        run={() => tray.setTrayScreenHistory(shown).then(unwrap)}
      />
      {!released && (keys.replay || keys.memory) && (
        <Shortcuts key={JSON.stringify(keys)} shortcuts={keys} />
      )}
      {values.screen_memory_daily_recap && memory.enabled && <DailyRecap />}
    </>
  );
}

/** Runs once per mount: its `key` is what it depends on. */
function Run({ run }: { run: () => Promise<unknown> }) {
  useMountEffect(() => {
    void run().catch((error) => console.error("[screen history]", error));
  });
  return null;
}

function Shortcuts({
  shortcuts: keys,
}: {
  shortcuts: { replay: string | null; memory: string | null };
}) {
  useMountEffect(() => {
    let disposed = false;
    chainRegistration(async () => {
      if (disposed) return;
      unwrap(await shortcuts.configureHistory(keys));
    }).catch((error) => {
      if (disposed) return;
      const message = describe(error);
      useScreenHistoryStatus.setState({ shortcutError: message });
      toast.error(message);
    });
    return () => {
      disposed = true;
      useScreenHistoryStatus.setState({ shortcutError: null });
      chainRegistration(async () => {
        unwrap(
          await shortcuts.configureHistory({ replay: null, memory: null }),
        );
      }).catch((error) => console.error("[screen history] unregister", error));
    };
  });
  return null;
}

/** Yesterday's recap, written once the day is over, when there is none. */
function DailyRecap() {
  const chosen = useChosenLanguageModel({
    provider: useConfigValue("screen_memory_recap_provider"),
    model: useConfigValue("screen_memory_recap_model"),
  });
  const language = useConfigValue("ai_language") ?? "en";
  const latest = useRef({ chosen, language });
  latest.current = { chosen, language };
  useMountEffect(() => {
    let tried = "";
    const write = async () => {
      const { chosen, language } = latest.current;
      const day = yesterday();
      if (!chosen || tried === day.day) return;
      const { recap } = unwrap(
        await screenHistory.memoryDay(day.day, day.from, day.until),
      );
      tried = day.day;
      if (!recap) await writeRecap(day, chosen, language);
    };
    const attempt = () =>
      void write().catch((error) =>
        console.warn("[screen memory] daily recap", error),
      );
    attempt();
    const timer = setInterval(attempt, RECAP_EVERY_MS);
    return () => clearInterval(timer);
  });
  return null;
}
