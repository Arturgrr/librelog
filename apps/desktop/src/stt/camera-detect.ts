import { t } from "@lingui/core/macro";
import { useEffect, useRef } from "react";

import { commands as detectCommands } from "@anlg/plugin-detect";
import { commands as notificationCommands } from "@anlg/plugin-notification";

import { isMainWebviewWindow } from "./window-control";

import { useConfigValue } from "~/shared/config";
import type { ListenerStore } from "~/store/zustand/listener";

export const CAMERA_POLL_MS = 10_000;

type CameraApp = { id: string; name: string };

/**
 * Remembers which apps had the camera on and returns the ones that just
 * turned it on, leaving out ignored apps. An app that keeps the camera on
 * is offered once; turning it off and on again offers it again.
 */
export function createCameraWatch() {
  let seen = new Set<string>();
  return (apps: readonly CameraApp[], ignored: readonly string[]) => {
    const fresh = apps.filter(
      (app) => !seen.has(app.id) && !ignored.includes(app.id),
    );
    seen = new Set(apps.map((app) => app.id));
    return fresh;
  };
}

/**
 * With camera detection on and nothing recording, asks when an app turns
 * the camera on whether you're in a meeting, as microphone detection does.
 * Answering Yes starts recording the same way. Platforms that cannot tell
 * which apps use the camera (macOS for now) never ask.
 */
export function useCameraMeetingDetect(store: ListenerStore) {
  const enabled = useConfigValue("camera_meeting_detect");
  const notificationsDisabled = useConfigValue("notification_disabled");
  const ignored = useConfigValue("ignored_platforms");
  const ignoredRef = useRef(ignored);
  ignoredRef.current = ignored;

  const active = enabled && !notificationsDisabled;

  useEffect(() => {
    if (!active || !isMainWebviewWindow()) {
      return;
    }
    const watch = createCameraWatch();
    let cancelled = false;
    let first = true;

    const check = async () => {
      const result = await detectCommands.listCameraUsingApplications();
      if (cancelled || result.status !== "ok" || result.data === null) {
        return;
      }
      const fresh = watch(result.data, ignoredRef.current ?? []);
      // The camera already on when detection starts is not a new call.
      if (first) {
        first = false;
        return;
      }
      if (fresh.length === 0 || store.getState().live.status !== "inactive") {
        return;
      }
      await notificationCommands.showNotification({
        key: `camera-detected:${fresh.map((app) => app.id).join(",")}`,
        title: t`Your camera turned on. Are you in a meeting?`,
        message: "",
        timeout: { secs: 15, nanos: 0 },
        source: {
          type: "mic_detected",
          app_names: fresh.map((app) => app.name),
          app_ids: fresh.map((app) => app.id),
        },
        start_time: null,
        participants: null,
        event_details: null,
        action_label: t`Yes`,
        action: null,
        action_menu: null,
        action_variant: null,
        options: null,
        footer: null,
        icon: null,
      });
    };

    const tick = () => {
      void check().catch((error) => {
        console.error("[camera-detect] check failed", error);
      });
    };
    tick();
    const interval = setInterval(tick, CAMERA_POLL_MS);
    return () => {
      cancelled = true;
      clearInterval(interval);
    };
  }, [active, store]);
}
