import { t } from "@lingui/core/macro";
import { useLingui } from "@lingui/react/macro";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { useEffect } from "react";

import {
  commands as capture,
  type CaptureEntry,
  events as captureEvents,
} from "@anlg/plugin-capture";
import { commands as opener } from "@anlg/plugin-opener2";
import {
  commands as tray,
  events,
  type TrayRecentCaptures,
} from "@anlg/plugin-tray";
import { commands as windows } from "@anlg/plugin-windows";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { CAPTURE_EDITED_EVENT, CAPTURES_QUERY_KEY } from "./keys";
import { captureOnLinux } from "./system";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { isAppContentLocked, useAppLock } from "~/lock/store";
import { useConfigValue } from "~/shared/config";
import { useDateTimeText } from "~/shared/hooks/useDateTimeText";

const RECENT_LIMIT = 8;

let trayUpdates: Promise<void> = Promise.resolve();

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

function showTrayMenu(menu: TrayRecentCaptures | null) {
  trayUpdates = trayUpdates
    .then(async () => {
      unwrap(await tray.setTrayRecentCaptures(menu));
    })
    .catch((error) => console.error("[capture] recent captures", error));
}

function editable(entry: CaptureEntry) {
  return (
    entry.kind === "screenshot" || (entry.kind === "video" && !captureOnLinux())
  );
}

async function openRecentCapture(id: string) {
  try {
    const entry = unwrap(await capture.listCaptures()).find(
      (recent) => recent.id === id,
    );
    if (!entry) {
      toast.error(t`This one is no longer in your captures.`);
      return;
    }
    if (editable(entry)) {
      unwrap(await windows.windowShow({ type: "captureEditor", value: id }));
    } else {
      unwrap(await opener.openPath(entry.path, null));
    }
  } catch (error) {
    toast.error(
      localizeExternalMessage(
        error instanceof Error ? error.message : String(error),
      ),
    );
  }
}

/**
 * The tray's "Recent captures" submenu, while Capture is on: the latest
 * ones, each opened in its editor or its app. Locked, it lists none.
 */
export function RecentCapturesTray() {
  const { t } = useLingui();
  const client = useQueryClient();
  const dateText = useDateTimeText();
  const lockApp = useConfigValue("lock_app");
  // Read again whenever the lock changes.
  useAppLock((state) => `${state.available}:${state.appUnlocked}`);
  const locked = isAppContentLocked(lockApp);
  const captures = useQuery({
    queryKey: CAPTURES_QUERY_KEY,
    queryFn: async () => unwrap(await capture.listCaptures()),
  });

  useMountEffect(() => {
    let disposed = false;
    const stops: (() => void)[] = [];
    const keep = (stop: () => void) => (disposed ? stop() : stops.push(stop));
    const refresh = () =>
      void client.invalidateQueries({ queryKey: CAPTURES_QUERY_KEY });
    void captureEvents.captureEvent
      .listen(({ payload }) => {
        if (payload.type === "captured") refresh();
      })
      .then(keep);
    void listen(CAPTURE_EDITED_EVENT, refresh).then(keep);
    return () => {
      disposed = true;
      for (const stop of stops) stop();
      showTrayMenu(null);
    };
  });

  // A menu opened before the app locked can still be clicked.
  useEffect(() => {
    if (locked) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void events.openRecentCaptureEvent
      .listen(({ payload }) => void openRecentCapture(payload.id))
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [locked]);

  const kinds: Record<CaptureEntry["kind"], string> = {
    screenshot: t`Picture`,
    video: t`Video`,
    gif: t`GIF`,
  };
  const entries = locked ? [] : (captures.data ?? []).slice(0, RECENT_LIMIT);
  const menu = JSON.stringify({
    title: t`Recent captures`,
    empty: locked
      ? t`Unlock Librelog to see your captures`
      : t`No captures yet`,
    items: entries.map((entry) => ({
      id: entry.id,
      label: `${kinds[entry.kind]} · ${dateText(entry.createdMs)}`,
    })),
  } satisfies TrayRecentCaptures);
  useEffect(() => {
    showTrayMenu(JSON.parse(menu) as TrayRecentCaptures);
  }, [menu]);
  return null;
}
