import { t } from "@lingui/core/macro";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useRef, useState } from "react";

import {
  commands as annotate,
  events as annotateEvents,
  type Finalized,
  type TranscriptInput,
  type VideoImport,
} from "@anlg/plugin-annotate";
import { type CaptureLabels, commands as capture } from "@anlg/plugin-capture";
import { commands as dictation, type FrontPlace } from "@anlg/plugin-dictation";
import {
  commands as localApi,
  events as localApiEvents,
} from "@anlg/plugin-local-api";
import {
  commands as notifications,
  events as notificationEvents,
} from "@anlg/plugin-notification";
import { commands as opener } from "@anlg/plugin-opener2";
import { commands as permissions } from "@anlg/plugin-permissions";
import { commands as shortcuts, events } from "@anlg/plugin-shortcut";
import { commands as transcription } from "@anlg/plugin-transcription";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import {
  createAnnotateFlow,
  narrationMicrophone,
  shellEscapePath,
} from "./flow";
import { createLastDestinations } from "./last-destination";
import { narrationNotices } from "./narration-notices";
import { chainRegistration } from "./registration";
import {
  type AnnotationRequest,
  createAnnotationRequests,
  requestKey,
} from "./requests";
import { annotateRuns, useAnnotateStatus } from "./state";
import {
  annotateAvailable,
  annotateInkColor,
  annotateOnLinux,
  annotateOnMac,
  annotateTarget,
  openScreenRecordingSettings,
} from "./system";

import { useCaptureLabels } from "~/capture/lifecycle";
import { findAnnotation } from "~/capture/meeting-captures";
import { captureAvailable } from "~/capture/system";
import { shortcutsReleased, useDictationStatus } from "~/dictation/state";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { getStoredSettingValues, useSettingsReady } from "~/settings/queries";
import { resolveConfigValue, useConfigValue } from "~/shared/config";
import { useShortcutKeys } from "~/shortcuts/bindings";
import { liveMeeting } from "~/stt/live-meeting";
import { holdLocalModel } from "~/stt/local-model-hold";
import { useMicrophoneDevice } from "~/stt/microphone-priority";
import { useRunBatch } from "~/stt/useRunBatch";
import { useSTTConnection } from "~/stt/useSTTConnection";

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

function describe(error: unknown) {
  return localizeExternalMessage(
    error instanceof Error ? error.message : String(error),
  );
}

export async function revealAnnotation(path: string) {
  unwrap(await opener.revealItemInDir(path));
}

/** Applies the retention setting now and hourly, whether Annotate is on or not. */
export function AnnotateRetention() {
  const settingsReady = useSettingsReady();
  const retention = useConfigValue("annotate_retention");
  if (!settingsReady || !annotateAvailable()) return null;
  return <ApplyRetention key={retention} retention={retention} />;
}

function ApplyRetention({ retention }: { retention: string }) {
  useMountEffect(() => {
    const preset =
      retention === "month" || retention === "forever" ? retention : "week";
    const apply = async () => {
      unwrap(await annotate.setRetention(preset));
    };
    apply().catch((error) => console.error("[annotate] retention", error));
  });
  return null;
}

export function AnnotateLifecycle() {
  const settingsReady = useSettingsReady();
  const enabled = useConfigValue("annotate_enabled");
  const phase = useAnnotateStatus((state) => state.phase);
  if (!settingsReady || !annotateAvailable() || !annotateRuns(enabled, phase)) {
    return null;
  }
  return <ActiveAnnotate />;
}

type Flow = ReturnType<typeof createAnnotateFlow>;

const BATCH_ID = `annotate-${crypto.randomUUID()}`;
const NARRATION_TOAST = "annotate-narration";

/**
 * What the mounted Annotate gives the flow: its transcriber, the speech-to-text
 * connection it uses, and the microphone.
 */
const live: {
  runBatch: ReturnType<typeof useRunBatch> | null;
  conn: ReturnType<typeof useSTTConnection>["conn"];
  microphone: string;
  avoidBluetooth: boolean;
  target: ReturnType<typeof annotateTarget>;
  clicks: boolean;
  pointing: boolean;
  inkColor: string;
  privacy: boolean;
  exclusions: Parameters<typeof dictation.placeInFront>[0];
  /** The words of its card; null leaves none, as Capture's setting says. */
  card: CaptureLabels | null;
} = {
  runBatch: null,
  conn: null,
  microphone: "",
  avoidBluetooth: true,
  target: "screen",
  clicks: true,
  pointing: true,
  inkColor: annotateInkColor(null),
  privacy: false,
  exclusions: null,
  card: null,
};
let shared: Flow | null = null;
let listening = false;

/** What the Annotate shortcut does, asked by an agent or a device key. */
export function annotateFromElsewhere(): boolean {
  if (!shared || !listening) return false;
  void shared.onShortcut(shared.phase === "recording" ? "stop" : "start");
  return true;
}

const REQUEST_NOTIFICATION_SECONDS = 60;

const destinations = createLastDestinations(localStorage);
/** The app or website each annotation of this run was recorded in. */
const recordedIn = new Map<string, string>();
/**
 * The meeting each one was recorded in: its card comes only once the
 * narration is transcribed, which may be after the meeting.
 */
const recordedDuring = new Map<string, string>();

/** The same card a capture leaves in the corner of the screen. */
async function showCard(id: string) {
  if (!live.card || !captureAvailable()) return;
  const annotation = await findAnnotation(id);
  unwrap(
    await capture.showAnnotationCard({
      id,
      path: annotation.contactSheet,
      durationMs: Math.round(annotation.durationMs),
      meeting: recordedDuring.get(id) ?? liveMeeting(),
      labels: live.card,
    }),
  );
}

/** The paste the native notification offers. */
let offered: { key: string; paste: () => void } | null = null;

/** The app and, where it has one, the window's title, short enough to read. */
function sessionName({ app, title }: FrontPlace) {
  if (!title || title === app) return app;
  return `${app} (${title.length > 40 ? `${title.slice(0, 39)}…` : title})`;
}

async function pasteInto(finalized: Finalized, destination: FrontPlace) {
  offered = null;
  try {
    unwrap(
      await dictation.pasteIntoPlace(
        [shellEscapePath(finalized.contactSheet), finalized.summary],
        destination,
      ),
    );
    const source = recordedIn.get(finalized.id);
    if (source) destinations.remember(source, destination);
  } catch (error) {
    destinations.forget(destination);
    toast.error(t`Could not paste into ${destination.app}`, {
      description: t`Its window may be closed. The summary is on the clipboard.`,
    });
    console.error("[annotate] paste into the last session", error);
  }
}

/** Offers the last session in a notification, for a Librelog nobody looks at. */
async function offerSession(finalized: Finalized, destination: FrontPlace) {
  if (document.hasFocus()) return;
  const stored = await getStoredSettingValues();
  if (resolveConfigValue("notification_disabled", stored)) return;
  const key = `annotation-paste:${finalized.id}`;
  offered = { key, paste: () => void pasteInto(finalized, destination) };
  const shown = await notifications.showNotification({
    key,
    title: t`Annotation ready`,
    message: t`Last time you pasted it into ${sessionName(destination)}.`,
    timeout: { secs: 20, nanos: 0 },
    source: null,
    start_time: null,
    participants: null,
    event_details: null,
    action_label: t`Paste there`,
    action: null,
    action_menu: null,
    action_variant: null,
    options: null,
    footer: null,
    icon: null,
  });
  if (shown.status === "error") throw new Error(shown.error);
}

/** Whose request it is, as the agent named itself. */
function asker(request: AnnotationRequest) {
  return request.from
    ? t`${request.from} asks you to show something`
    : t`An AI agent asks you to show something`;
}

async function notifyOfRequest(request: AnnotationRequest) {
  const stored = await getStoredSettingValues();
  if (resolveConfigValue("notification_disabled", stored)) return;
  const shown = await notifications.showNotification({
    key: requestKey(request.id),
    title: asker(request),
    message: request.message,
    timeout: { secs: REQUEST_NOTIFICATION_SECONDS, nanos: 0 },
    source: null,
    start_time: null,
    participants: null,
    event_details: null,
    action_label: t`Record`,
    action: null,
    action_menu: null,
    action_variant: null,
    options: null,
    footer: null,
    icon: null,
  });
  if (shown.status === "error") throw new Error(shown.error);
}

/** What agents ask to be shown, answered by the next annotation. */
const requests = createAnnotationRequests({
  report: (id, state) =>
    void localApi
      .setAnnotationRequest(id, state)
      .catch((error) => console.error("[annotate] request", error)),
  show: (request) => {
    toast(asker(request), {
      id: requestKey(request.id),
      description: request.message,
      duration: Infinity,
      action: {
        label: t`Record`,
        onClick: () => void annotateFlow().start(),
      },
      closeButton: true,
      onDismiss: () => requests.decline(request.id),
    });
    void notifyOfRequest(request).catch((error) =>
      console.error("[annotate] request notification", error),
    );
  },
  hide: (request) => {
    toast.dismiss(requestKey(request.id));
  },
  unavailable: () =>
    live.privacy ? "Show is paused while Privacy Mode is on." : null,
});

/** Makes an annotation of a ready video; Annotate must be on. */
export async function annotateVideo(video: VideoImport) {
  await annotateFlow().importVideo(video);
}

/**
 * Takes the requests agents make through the local API, also while Annotate
 * is off, so they are told at once instead of waiting for nobody.
 */
export function AnnotationRequests() {
  const enabled = useConfigValue("annotate_enabled");
  const on = useRef(enabled);
  on.current = enabled;
  useMountEffect(() => {
    const listening = localApiEvents.annotationRequest.listen(({ payload }) => {
      if (!annotateAvailable() || !on.current) {
        void localApi
          .setAnnotationRequest(payload.id, {
            state: "failed",
            message: annotateAvailable()
              ? "Show is turned off. It is in Librelog's Settings > Show."
              : "Show isn't available in this Librelog.",
          })
          .catch((error) => console.error("[annotate] request", error));
        return;
      }
      requests.ask(payload, useAnnotateStatus.getState().phase);
    });
    return () => {
      void listening.then((unlisten) => unlisten());
      requests.close("Librelog's local API was turned off.");
    };
  });
  return null;
}

/**
 * One flow for the window's lifetime, outside React: a stopped annotation is
 * finished by the flow that stopped it even when Annotate remounts, and a
 * remount's recovery never starts a second transcription of it.
 */
function annotateFlow(): Flow {
  if (shared) return shared;
  const narration = narrationNotices({
    lost: () =>
      toast.warning(t`The narration isn't being recorded.`, {
        id: NARRATION_TOAST,
        description: t`The microphone stopped or could not be opened. The screen keeps recording, and the narration resumes if the microphone comes back.`,
      }),
    back: () =>
      toast(t`The microphone is recording the narration again.`, {
        id: NARRATION_TOAST,
      }),
  });
  shared = createAnnotateFlow({
    plugin: {
      status: async () => unwrap(await annotate.status()),
      screenRecording: async () => unwrap(await annotate.screenRecording()),
      requestScreenRecording: async () =>
        unwrap(await annotate.requestScreenRecording()),
      start: async (narrate) => {
        if (live.privacy)
          throw new Error(t`Show is paused while Privacy Mode is on.`);
        const microphone = await narrationMicrophone(
          async () => unwrap(await transcription.getCurrentMicrophoneDevice()),
          live.microphone || null,
        );
        const meeting = liveMeeting();
        // Read before the selector, and never what keeps the screen waiting.
        const place = dictation.placeInFront(live.exclusions).catch(() => null);
        const started = unwrap(
          await annotate.start(
            microphone,
            live.avoidBluetooth,
            narrate,
            {
              discardQuestion: t`Discard?`,
              discard: t`Discard`,
              keep: t`Keep`,
              draw: t`Draw`,
              stop: t`Stop`,
              unheard: t`The narration isn't being recorded`,
              areaHint: t`Drag to record · Space for a window · Return for the whole screen · Esc to cancel`,
              windowHint: t`Click a window · Space for an area · Esc to cancel`,
            },
            {
              target: live.target,
              clicks: live.clicks,
              pointing: live.pointing,
              inkColor: live.inkColor,
            },
          ),
        );
        const during = liveMeeting() ?? meeting;
        if (during) recordedDuring.set(started.id, during);
        const source = await place;
        if (source) recordedIn.set(started.id, source.key);
        return started;
      },
      importVideo: async (video) => {
        if (live.privacy)
          throw new Error(t`Show is paused while Privacy Mode is on.`);
        return unwrap(await annotate.importVideo(video));
      },
      stop: async () => unwrap(await annotate.stop()),
      finalize: async (annotation, transcript) =>
        unwrap(await annotate.finalize(annotation, transcript)),
      cancel: async () => {
        unwrap(await annotate.cancel());
      },
      setInkMode: async (mode) => {
        unwrap(await annotate.setInkMode(mode));
      },
      togglePen: async () => {
        unwrap(await annotate.togglePen());
      },
      latest: async () => unwrap(await annotate.latest()),
    },
    microphoneAuthorized: async () =>
      unwrap(await permissions.checkPermission("microphone")) === "authorized",
    picksFirst: () => live.target !== "screen",
    transcribe: async (audioPath) => {
      let words: TranscriptInput["words"] = [];
      const runBatch = live.runBatch;
      if (!runBatch) throw new Error("Show is not running.");
      const used = await runBatch(audioPath, {
        deferAudioFinalization: true,
        notifyOnCompletion: false,
        numSpeakers: 1,
        handlePersist: (heard) => {
          words = heard
            .slice()
            .sort((a, b) => a.start_ms - b.start_ms)
            .map((word) => ({
              startMs: Math.max(0, Math.round(word.start_ms)),
              endMs: Math.max(0, Math.round(word.end_ms)),
              text: word.text,
            }));
        },
      });
      const text = (words ?? [])
        .map((word) => word.text)
        .join("")
        .replace(/\s+/gu, " ")
        .trim();
      if (!text) return null;
      return { provider: used.provider, model: used.model, text, words };
    },
    // The 20-minute cap, and preparing the annotation.
    holdModel: () => holdLocalModel(live.conn, 25 * 60_000),
    copy: (text) => writeText(text),
    insert: async (text) => {
      unwrap(await dictation.insertText(text));
    },
    onPasted: (finalized) => {
      const source = recordedIn.get(finalized.id);
      if (!source) return;
      void dictation
        .placeInFront(live.exclusions)
        .then((place) => {
          if (!place) return;
          // A desktop that names no window (GNOME on Wayland) can't bring it back.
          if (annotateOnLinux() && !place.target.window) return;
          destinations.remember(source, place);
        })
        .catch((error) => console.error("[annotate] destination", error));
    },
    sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
    setRecording: async (recording) => {
      unwrap(await shortcuts.setAnnotateRecording(recording));
    },
    notify: {
      ready: (finalized: Finalized) => {
        const asked = requests.pending !== null;
        requests.ready(finalized.id);
        void showCard(finalized.id).catch((error) =>
          console.error("[annotate] card", error),
        );
        const source = recordedIn.get(finalized.id);
        // An agent that asked for it gets it without a paste.
        const session = source && !asked ? destinations.suggest(source) : null;
        const show = {
          label: annotateOnMac() ? t`Show in Finder` : t`Show in folder`,
          onClick: () =>
            void revealAnnotation(finalized.contactSheet).catch(
              (error: unknown) => toast.error(describe(error)),
            ),
        };
        toast.success(t`Annotation ready`, {
          description: session
            ? t`Its summary is on the clipboard. Last time you pasted it into ${sessionName(session)}.`
            : t`Its summary is on the clipboard. Use your Paste last annotation shortcut in your coding agent to paste it with its image.`,
          duration: 8_000,
          action: session
            ? {
                label: t`Paste there`,
                onClick: () => void pasteInto(finalized, session),
              }
            : show,
          secondaryAction: session ? show : undefined,
        });
        if (session) {
          void offerSession(finalized, session).catch((error) =>
            console.error("[annotate] session notification", error),
          );
        }
      },
      screenRecordingDenied: () =>
        toast.error(t`Librelog can't record the screen.`, {
          description: t`Allow Librelog in System Settings › Privacy & Security › Screen Recording, then try again.`,
          duration: Infinity,
          action: {
            label: t`Open System Settings`,
            onClick: () =>
              void openScreenRecordingSettings().catch((error: unknown) =>
                toast.error(describe(error)),
              ),
          },
        }),
      needsRestart: () =>
        toast.warning(t`Quit and reopen Librelog to record the screen.`, {
          description: t`macOS applies the Screen Recording permission after a relaunch.`,
        }),
      microphoneDenied: () =>
        toast.warning(
          t`This annotation records the screen without narration.`,
          {
            description: t`Enable microphone permission in Settings > Privacy and permissions to narrate.`,
          },
        ),
      narration: (heard) => narration.heard(heard),
      transcriptionFailed: (error) => {
        console.error("[annotate] transcription", error);
        toast.warning(
          t`The narration could not be transcribed. The annotation is saved without it.`,
        );
      },
      transcriptionWaiting: () =>
        toast(t`Waiting to transcribe the narration`, {
          description: annotateOnMac()
            ? t`Another recording is being transcribed on this Mac. The annotation will be ready when it finishes.`
            : t`Another recording is being transcribed on this computer. The annotation will be ready when it finishes.`,
        }),
      nothingToPaste: () => toast(t`There's no annotation to paste yet.`),
      stillPreparing: () =>
        toast(t`The annotation is still being prepared.`, {
          description: t`Paste it again once the capsule shows it is ready.`,
        }),
      busy: () => toast(t`Another annotation is being recorded or prepared.`),
      error: (error) => {
        requests.failed(error instanceof Error ? error.message : String(error));
        toast.error(describe(error));
      },
    },
    onPhase: (phase) => {
      requests.onPhase(phase);
      if (phase !== "recording") narration.reset();
      useAnnotateStatus.setState({ phase });
    },
  });
  return shared;
}

function ActiveAnnotate() {
  const shortcut = useConfigValue("annotate_shortcut");
  const paste = useConfigValue("annotate_paste_shortcut");
  const pen = useShortcutKeys("annotate_pen_shortcut");
  const released = useDictationStatus(shortcutsReleased);
  const [flow, setFlow] = useState<Flow | null>(null);
  const runBatch = useRunBatch(BATCH_ID, "annotate");
  const microphone = useMicrophoneDevice();
  // The setting dictation's microphone shares: a Bluetooth headset's
  // microphone drops what it plays to call quality while narrating too.
  const avoidBluetooth = useConfigValue("dictation_avoid_bluetooth_microphone");
  const target = annotateTarget(useConfigValue("annotate_target"));
  live.runBatch = runBatch;
  const { conn } = useSTTConnection("annotate");
  live.conn = conn;
  live.microphone = microphone;
  live.avoidBluetooth = avoidBluetooth;
  live.target = target;
  live.clicks = useConfigValue("annotate_clicks");
  live.pointing = useConfigValue("annotate_pointing");
  live.inkColor = annotateInkColor(useConfigValue("annotate_ink_color"));
  const labels = useCaptureLabels().screenshot;
  live.card = useConfigValue("capture_show_card") ? labels : null;
  live.privacy = useConfigValue("privacy_mode");
  live.exclusions = useConfigValue("dictation_context_exclusions");

  useMountEffect(() => {
    let disposed = false;
    const unlisteners: (() => void)[] = [];
    const flow = annotateFlow();
    listening = true;
    const subscribed = Promise.allSettled([
      annotateEvents.annotateEvent.listen(
        ({ payload }) => void flow.onEvent(payload),
      ),
      events.annotateShortcutEvent.listen(({ payload }) => {
        if (useDictationStatus.getState().capturingShortcut) return;
        void flow.onShortcut(payload.type);
      }),
      events.pasteLastAnnotationEvent.listen(() => void flow.pasteLast()),
      notificationEvents.notificationEvent.listen(({ payload }) => {
        if (
          offered?.key === payload.key &&
          (payload.type === "notification_accept" ||
            payload.type === "notification_confirm")
        ) {
          offered.paste();
          return;
        }
        const asked = requests.pending;
        if (!asked || payload.key !== requestKey(asked.id)) return;
        if (
          payload.type === "notification_accept" ||
          payload.type === "notification_confirm"
        ) {
          void flow.start();
        } else if (payload.type === "notification_dismiss") {
          requests.decline(asked.id);
        }
      }),
    ]).then((results) => {
      for (const result of results) {
        if (result.status === "rejected") {
          console.error("[annotate] listen", result.reason);
        } else if (disposed) result.value();
        else unlisteners.push(result.value);
      }
    });
    // A recording that outlived a reload, or stopped while nobody listened:
    // once listening, so a stop in between is not missed.
    void subscribed.then(() => {
      if (!disposed) void flow.recover();
    });
    setFlow(flow);
    return () => {
      disposed = true;
      listening = false;
      for (const stop of unlisteners) stop();
    };
  });

  if (!flow || released) return null;
  return (
    <AnnotateShortcuts
      key={`${shortcut}:${paste}:${pen.join()}`}
      shortcut={shortcut}
      paste={paste}
      pen={pen}
    />
  );
}

// Registered again when any shortcut changes, and released while a
// shortcut recorder listens for keys. The pen's is held only while a
// recording runs.
function AnnotateShortcuts({
  shortcut,
  paste,
  pen,
}: {
  shortcut: string;
  paste: string;
  pen: string[];
}) {
  useMountEffect(() => {
    let disposed = false;
    chainRegistration(async () => {
      if (disposed) return;
      unwrap(
        await shortcuts.configureAnnotate(shortcut || null, paste || null, pen),
      );
      useAnnotateStatus.setState({ error: null });
    }).catch((error) => {
      if (disposed) return;
      const message = describe(error);
      useAnnotateStatus.setState({ error: message });
      toast.error(message);
    });
    return () => {
      disposed = true;
      useAnnotateStatus.setState({ error: null });
      chainRegistration(async () => {
        unwrap(await shortcuts.configureAnnotate(null, null, []));
      }).catch((error) => console.error("[annotate] unregister", error));
    };
  });
  return null;
}
