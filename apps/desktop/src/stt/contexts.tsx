import React, { createContext, useContext, useRef } from "react";
import { useStore } from "zustand";
import { useShallow } from "zustand/shallow";

import { useMeetingAppLog } from "./app-window-log";
import { useCameraMeetingDetect } from "./camera-detect";
import { useHandleDetectEvents } from "./detect-events";
import { useForgottenMeetingStop } from "./forgotten-meeting-stop";
import { useMicrophoneFailover } from "./microphone-priority";
import { useRecordingTimeLimit } from "./recording-time-limit";
import { useSystemAudioSilenceWarning } from "./system-audio-silence";

import {
  createListenerStore,
  type ListenerStore,
} from "~/store/zustand/listener";

export {
  AUTO_STOP_CONFIRM_DELAY_MS,
  AUTO_STOP_NETWORK_HOLD_MS,
  AUTO_STOP_RECENT_OFFLINE_MS,
} from "./auto-stop";

const ListenerContext = createContext<ListenerStore | null>(null);

export const ListenerProvider = ({
  children,
  store,
}: {
  children: React.ReactNode;
  store: ListenerStore;
}) => {
  useHandleDetectEvents(store);
  useCameraMeetingDetect(store);
  useMeetingAppLog(store);
  useRecordingTimeLimit(store);
  useForgottenMeetingStop(store);
  useSystemAudioSilenceWarning(store);
  useMicrophoneFailover(store);

  const storeRef = useRef<ListenerStore | null>(null);
  if (!storeRef.current) {
    storeRef.current = store;
  }

  return (
    <ListenerContext.Provider value={storeRef.current}>
      {children}
    </ListenerContext.Provider>
  );
};

export const useListener = <T,>(
  selector: Parameters<
    typeof useStore<ReturnType<typeof createListenerStore>, T>
  >[1],
) => {
  const store = useContext(ListenerContext);

  if (!store) {
    throw new Error("'useListener' must be used within a 'ListenerProvider'");
  }

  return useStore(store, useShallow(selector));
};
