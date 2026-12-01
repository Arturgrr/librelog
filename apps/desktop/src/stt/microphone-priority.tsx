import { t } from "@lingui/core/macro";
import { create } from "zustand";

import { commands as transcriptionCommands } from "@anlg/plugin-transcription";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { isMainWebviewWindow } from "./window-control";

import { useConfigValue } from "~/shared/config";
import { useLatestRef } from "~/shared/hooks/useLatestRef";
import type { ListenerStore } from "~/store/zustand/listener";

// Often enough to follow a headset coming and going, and cheap: it lists the
// devices, it doesn't open one.
const DEVICE_POLL_MS = 3_000;

async function listMicrophones() {
  const result = await transcriptionCommands.listMicrophoneDevices();
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/**
 * The microphone to record from: the first one in `priority` that is
 * connected, or `fallback` (the chosen microphone, empty for the system
 * default) when none is.
 */
export function pickMicrophone(
  priority: string[],
  connected: string[],
  fallback: string,
) {
  return priority.find((name) => connected.includes(name)) ?? fallback;
}

/**
 * The microphone a running recording moves to: none while the one it
 * records from is still connected, so a preferred one coming back waits for
 * the next recording.
 */
export function microphoneAfterDeviceChange(
  current: string | null,
  priority: string[],
  connected: string[],
  fallback: string,
): string | null {
  if (!current || connected.includes(current)) return null;
  const next = pickMicrophone(priority, connected, fallback);
  return next === current ? null : next;
}

const useConnectedMicrophones = create<{ devices: string[] | null }>(() => ({
  devices: null,
}));

/** The microphone a dictation or meeting starting now records from. */
export function useMicrophoneDevice() {
  const priority = useConfigValue("microphone_priority");
  const fallback = useConfigValue("microphone_device");
  const devices = useConnectedMicrophones((state) => state.devices);
  if (priority.length === 0 || !devices) return fallback;
  return pickMicrophone(priority, devices, fallback);
}

/**
 * Keeps the connected microphones current while there is an order to follow,
 * so a recording starts without waiting to list them.
 */
export function MicrophoneDevicesWatch() {
  const priority = useConfigValue("microphone_priority");
  if (priority.length === 0) return null;
  return <ConnectedMicrophones />;
}

function ConnectedMicrophones() {
  useMountEffect(() => {
    const refresh = () =>
      void listMicrophones()
        .then((devices) => useConnectedMicrophones.setState({ devices }))
        .catch((error) =>
          console.warn("[listener] failed to list microphones", error),
        );
    refresh();
    const interval = setInterval(refresh, DEVICE_POLL_MS);
    return () => {
      clearInterval(interval);
      useConnectedMicrophones.setState({ devices: null });
    };
  });
  return null;
}

/**
 * Moves a meeting recording to the next microphone in the order when the one
 * it records from disappears.
 */
export function useMicrophoneFailover(store: ListenerStore) {
  const priority = useConfigValue("microphone_priority");
  const fallback = useConfigValue("microphone_device");
  const latest = useLatestRef({ priority, fallback });

  useMountEffect(() => {
    if (!isMainWebviewWindow()) {
      return;
    }

    let checking = false;
    let requested: { sessionId: string; device: string } | null = null;
    const check = async () => {
      const { priority, fallback } = latest.current;
      const { live } = store.getState();
      if (checking || priority.length === 0) return;
      if (live.status !== "active" || !live.sessionId) {
        requested = null;
        return;
      }
      checking = true;
      try {
        const sessionId = live.sessionId;
        const current =
          requested?.sessionId === sessionId ? requested.device : live.device;
        const next = microphoneAfterDeviceChange(
          current,
          priority,
          await listMicrophones(),
          fallback,
        );
        if (next === null || store.getState().live.sessionId !== sessionId) {
          return;
        }
        const result = await transcriptionCommands.retryAudioCapture(
          sessionId,
          next || null,
        );
        if (result.status === "error") throw new Error(result.error);
        // Only a switch that worked is remembered, so a failed one is tried
        // again on the next check.
        requested = { sessionId, device: next };
        toast.info(
          next
            ? t`Recording from ${next}`
            : t`Recording from the default microphone`,
          {
            id: `microphone-failover:${sessionId}`,
            description: t`The microphone you were using was disconnected.`,
          },
        );
      } catch (error) {
        console.error("[listener] failed to switch microphones", error);
      } finally {
        checking = false;
      }
    };

    const interval = setInterval(() => void check(), DEVICE_POLL_MS);
    return () => clearInterval(interval);
  });
}
