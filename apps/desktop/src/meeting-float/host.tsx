import { getCurrentWindow } from "@tauri-apps/api/window";
import { useRef } from "react";

import {
  commands as windowsCommands,
  events as windowsEvents,
} from "@anlg/plugin-windows";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import {
  createMeetingFloatLabelContext,
  createMeetingFloatRenderRequest,
  type MeetingFloatData,
  subscribeMeetingFloatData,
} from "./hooks";
import {
  getCurrentFloatingBarColorScheme,
  getFloatingLiveCaptionToggleVisible,
  getFloatingRouteState,
  isSameFloatingRouteState,
  type FloatingRouteState,
  type ListenerState,
} from "./route-state";
import {
  DEFAULT_FLOATING_OVERLAY_SETTINGS,
  FLOATING_OVERLAY_SETTING_KEYS,
  getFloatingOverlaySettings,
  getSettingsValuesFromNativeChange,
  type FloatingOverlaySettings,
} from "./settings";
import {
  createFloatingSpeakerLabeler,
  type FloatingSpeakerLabels,
} from "./speaker-labels";
import { isFloatingBarSupported } from "./support";
import {
  createFloatingMeetingWindowSynchronizer,
  hideFloatingMeetingPanel,
  hideLiveCaptionPanel,
} from "./window-panel";

import {
  setSettingValue,
  useSetSettingValues,
  useStoredSettingValue,
} from "~/settings/queries";
import { useConfigValue, useConfigValues } from "~/shared/config";
import { useLatestRef } from "~/shared/hooks/useLatestRef";
import { listenerStore } from "~/store/zustand/listener/instance";
import type { RenderLabelContext } from "~/stt/live-segment";

export {
  getFloatingRouteState,
  getFloatingTranscriptBubbles,
} from "./route-state";

export function FloatingMeetingWindowHost() {
  const floatingBarEnabled = useConfigValue("show_floating_bar");
  const storedSettings = useConfigValues(FLOATING_OVERLAY_SETTING_KEYS);
  const overlaySettings = getFloatingOverlaySettings(storedSettings);
  const floatingOverlaySupported = isFloatingBarSupported();
  const sttProvider = useStoredSettingValue("current_stt_provider").value;

  return (
    <>
      {floatingOverlaySupported && (
        <>
          <FloatingOverlaySettingsEventSync />
          <LiveCaptionDefaultVisibilitySync />
        </>
      )}
      {floatingOverlaySupported ? (
        <FloatingMeetingWindowSync
          settings={overlaySettings}
          enabled={floatingBarEnabled}
          sttProvider={sttProvider ?? null}
        />
      ) : (
        <FloatingMeetingWindowDisabled />
      )}
      <LiveCaptionWindowDisabled />
    </>
  );
}

function FloatingOverlaySettingsEventSync() {
  const setSettingValues = useSetSettingValues();

  useMountEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;

    windowsEvents.floatingBarSettingsChange
      .listen((event) => {
        if (cancelled) {
          return;
        }

        const values = getSettingsValuesFromNativeChange(event.payload);
        if (Object.keys(values).length === 0) {
          return;
        }

        setSettingValues(values);
      })
      .then((nextUnlisten) => {
        if (cancelled) {
          nextUnlisten();
          return;
        }

        unlisten = nextUnlisten;
      });

    return () => {
      cancelled = true;
      unlisten?.();
    };
  });

  return null;
}

function LiveCaptionDefaultVisibilitySync() {
  useMountEffect(() => {
    let appliedSessionId: string | null = null;

    const applyDefaultVisibility = (state: ListenerState) => {
      if (state.live.status !== "active" || !state.live.sessionId) {
        appliedSessionId = null;
        return;
      }

      if (appliedSessionId === state.live.sessionId) {
        return;
      }

      appliedSessionId = state.live.sessionId;
      void setSettingValue("live_caption_minimized", true);
    };

    applyDefaultVisibility(listenerStore.getState());

    const unsubscribe = listenerStore.subscribe((state) => {
      applyDefaultVisibility(state);
    });

    return () => {
      unsubscribe();
    };
  });

  return null;
}
function FloatingMeetingWindowDisabled() {
  useMountEffect(() => {
    void hideFloatingMeetingPanel();
  });

  return null;
}

function LiveCaptionWindowDisabled() {
  useMountEffect(() => {
    void hideLiveCaptionPanel();
  });

  return null;
}

function FloatingMeetingWindowSync({
  settings,
  enabled,
  sttProvider,
}: {
  settings: FloatingOverlaySettings;
  enabled: boolean;
  sttProvider: string | null;
}) {
  const settingsRef = useLatestRef(settings);
  const sttProviderRef = useLatestRef(sttProvider);
  const enabledRef = useLatestRef(enabled);
  const refreshSettingsRef = useRef<() => void>(() => {});

  useMountEffect(() => {
    let meetingData: MeetingFloatData = { sessions: {}, humanNames: {} };
    let routeState: FloatingRouteState | null = null;
    let hasRouteState = false;
    let cancelled = false;
    // The bar repeats what the main window already shows, so it steps aside
    // while that window is in front.
    let mainWindowFocused = false;
    // The transcript opened by the pointer closes with the bar.
    let peek = false;
    const windowSynchronizer = createFloatingMeetingWindowSynchronizer();
    let unsubscribeMeetingData: (() => Promise<void>) | null = null;
    const unlisteners: Array<() => void> = [];
    const speakerLabeler = createFloatingSpeakerLabeler(() => {
      if (!cancelled) refreshCurrentRouteState(true);
    });

    const updateRouteState = (nextRouteState: FloatingRouteState | null) => {
      if (
        hasRouteState &&
        isSameFloatingRouteState(nextRouteState, routeState)
      ) {
        return;
      }

      hasRouteState = true;
      routeState = nextRouteState;
      windowSynchronizer.update(routeState);
    };
    const refreshCurrentRouteState = (refreshTranscriptBubbles = false) => {
      const state = listenerStore.getState();
      const transcriptBubbles =
        !refreshTranscriptBubbles &&
        routeState?.sessionId === state.live.sessionId
          ? routeState.transcriptBubbles
          : undefined;
      updateRouteState(
        enabledRef.current && !mainWindowFocused
          ? getCurrentFloatingRouteState(
              state,
              settingsRef.current,
              getFloatingLiveCaptionToggleVisible(state),
              meetingData,
              transcriptBubbles,
              speakerLabeler.labels,
              sttProviderRef.current,
              peek,
            )
          : null,
      );
      if (!routeState) peek = false;
    };
    const resolveSpeakerLabels = () => {
      const state = listenerStore.getState();
      const sessionId =
        enabledRef.current && state.live.status === "active"
          ? state.live.sessionId
          : null;
      speakerLabeler.update(
        sessionId,
        state.liveSegments,
        sessionId
          ? createMeetingFloatRenderRequest(meetingData, sessionId)
          : null,
      );
    };
    refreshSettingsRef.current = refreshCurrentRouteState;

    windowsEvents.floatingBarStop
      .listen(() => {
        if (
          !enabledRef.current ||
          listenerStore.getState().live.status !== "active"
        )
          return;
        windowSynchronizer.update(null);
        listenerStore.getState().stop();
      })
      .then((unlisten) => {
        if (cancelled) {
          unlisten();
          return;
        }

        unlisteners.push(unlisten);
      });

    windowsEvents.floatingBarSetPaused
      .listen(({ payload }) => {
        const state = listenerStore.getState();
        if (!enabledRef.current || state.live.status !== "active") return;
        state.setPaused(payload.paused);
      })
      .then((unlisten) => {
        if (cancelled) {
          unlisten();
          return;
        }

        unlisteners.push(unlisten);
      });

    windowsEvents.floatingBarSetMicMuted
      .listen(({ payload }) => {
        const state = listenerStore.getState();
        if (!enabledRef.current || state.live.status !== "active") return;
        state.setMicMutedByYou(payload.muted);
      })
      .then((unlisten) => {
        if (cancelled) {
          unlisten();
          return;
        }

        unlisteners.push(unlisten);
      });

    windowsEvents.floatingBarPeek
      .listen(({ payload }) => {
        if (!routeState || peek === payload.open) return;
        peek = payload.open;
        refreshCurrentRouteState();
      })
      .then((unlisten) => {
        if (cancelled) {
          unlisten();
          return;
        }

        unlisteners.push(unlisten);
      });

    windowsEvents.floatingBarOpenMain
      .listen(async () => {
        await windowsCommands.windowShow({ type: "main" });
      })
      .then((unlisten) => {
        if (cancelled) {
          unlisten();
          return;
        }

        unlisteners.push(unlisten);
      });

    const mainWindow = getCurrentWindow();
    // The first answer to isFocused can arrive after a newer focus event.
    let focusEventArrived = false;
    const applyMainWindowFocus = (focused: boolean) => {
      if (cancelled || focused === mainWindowFocused) return;
      mainWindowFocused = focused;
      refreshCurrentRouteState();
    };
    mainWindow
      .onFocusChanged(({ payload }) => {
        focusEventArrived = true;
        applyMainWindowFocus(payload);
      })
      .then((unlisten) => {
        if (cancelled) {
          unlisten();
          return;
        }

        unlisteners.push(unlisten);
      });
    void mainWindow
      .isFocused()
      .then((focused) => {
        if (!focusEventArrived) applyMainWindowFocus(focused);
      })
      .catch(() => {});

    resolveSpeakerLabels();
    refreshCurrentRouteState();

    const unsubscribe = listenerStore.subscribe((state, previousState) => {
      if (!haveFloatingRouteInputsChanged(state, previousState)) {
        return;
      }

      const transcriptChanged =
        state.liveSegments !== previousState.liveSegments ||
        state.live.sessionId !== previousState.live.sessionId;
      if (transcriptChanged) {
        resolveSpeakerLabels();
      }
      refreshCurrentRouteState(transcriptChanged);
    });

    void subscribeMeetingFloatData(
      (nextData) => {
        meetingData = nextData;
        resolveSpeakerLabels();
        refreshCurrentRouteState(true);
      },
      (error) => {
        console.error("Failed to read floating meeting data:", error);
      },
    )
      .then((unsubscribe) => {
        if (cancelled) {
          void unsubscribe();
        } else {
          unsubscribeMeetingData = unsubscribe;
        }
      })
      .catch((error) => {
        console.error("Failed to subscribe to floating meeting data:", error);
      });

    const unsubscribeAppliedTheme = subscribeToAppliedTheme(() => {
      refreshCurrentRouteState();
    });
    const handleConnectivityChange = () => refreshCurrentRouteState();
    window.addEventListener("online", handleConnectivityChange);
    window.addEventListener("offline", handleConnectivityChange);

    return () => {
      cancelled = true;
      refreshSettingsRef.current = () => {};
      speakerLabeler.dispose();
      unsubscribe();
      unsubscribeAppliedTheme();
      window.removeEventListener("online", handleConnectivityChange);
      window.removeEventListener("offline", handleConnectivityChange);
      void unsubscribeMeetingData?.();
      unlisteners.forEach((unlisten) => unlisten());
      void windowSynchronizer.dispose();
    };
  });

  return (
    <FloatingMeetingWindowSettingsSync
      key={JSON.stringify([settings, enabled, sttProvider])}
      onSettingsChange={() => refreshSettingsRef.current()}
    />
  );
}

function FloatingMeetingWindowSettingsSync({
  onSettingsChange,
}: {
  onSettingsChange: () => void;
}) {
  useMountEffect(onSettingsChange);
  return null;
}

function getCurrentFloatingRouteState(
  state: ListenerState,
  settings: FloatingOverlaySettings = DEFAULT_FLOATING_OVERLAY_SETTINGS,
  liveCaptionToggleVisible = false,
  meetingData?: MeetingFloatData,
  transcriptBubbles?: FloatingRouteState["transcriptBubbles"],
  speakerLabels?: FloatingSpeakerLabels,
  sttProvider?: string | null,
  liveCaptionPeek = false,
): FloatingRouteState | null {
  return getFloatingRouteState(state, {
    sttProvider,
    liveCaptionPeek,
    colorScheme: getCurrentFloatingBarColorScheme(),
    settings,
    liveCaptionToggleVisible,
    sessionTitle: getFloatingSessionTitle(state, meetingData),
    speakerLabelContext: getFloatingSpeakerLabelContext(state, meetingData),
    speakerLabels,
    transcriptBubbles,
  });
}

export function haveFloatingRouteInputsChanged(
  state: ListenerState,
  previousState: ListenerState,
) {
  return (
    state.live.captureHealth !== previousState.live.captureHealth ||
    state.live.lastError !== previousState.live.lastError ||
    state.live.status !== previousState.live.status ||
    state.live.sessionId !== previousState.live.sessionId ||
    state.live.loadingPhase !== previousState.live.loadingPhase ||
    state.live.lastErrorIsAudioRelated !==
      previousState.live.lastErrorIsAudioRelated ||
    state.live.amplitude.mic !== previousState.live.amplitude.mic ||
    state.live.amplitude.speaker !== previousState.live.amplitude.speaker ||
    state.live.degraded !== previousState.live.degraded ||
    Boolean(state.live.lastError) !== Boolean(previousState.live.lastError) ||
    state.live.liveTranscriptionActive !==
      previousState.live.liveTranscriptionActive ||
    state.live.requestedLiveTranscription !==
      previousState.live.requestedLiveTranscription ||
    state.live.transcriptionStalled !==
      previousState.live.transcriptionStalled ||
    state.live.paused !== previousState.live.paused ||
    state.live.muted !== previousState.live.muted ||
    state.live.mutedBy.you !== previousState.live.mutedBy.you ||
    state.liveSegments !== previousState.liveSegments
  );
}

function getFloatingSessionTitle(
  state: ListenerState,
  meetingData: MeetingFloatData | undefined,
) {
  const sessionId = state.live.sessionId;
  if (!sessionId) {
    return null;
  }

  return meetingData?.sessions[sessionId]?.title ?? null;
}

function getFloatingSpeakerLabelContext(
  state: ListenerState,
  meetingData: MeetingFloatData | undefined,
): RenderLabelContext | undefined {
  if (!meetingData || !state.live.sessionId) {
    return undefined;
  }

  return createMeetingFloatLabelContext(meetingData, state.live.sessionId);
}

function subscribeToAppliedTheme(onStoreChange: () => void) {
  if (
    typeof document === "undefined" ||
    typeof MutationObserver === "undefined"
  ) {
    return () => {};
  }

  const observer = new MutationObserver(onStoreChange);
  observer.observe(document.documentElement, {
    attributeFilter: ["class"],
    attributes: true,
  });
  return () => observer.disconnect();
}
