import type {
  CaptureEntry,
  CaptureEvent,
  CaptureLabels,
  CaptureOutcome,
  CaptureStatus,
  RecordingOptions,
  RecordingOutput,
  RecordingRequest,
  RecordingStart,
  ScreenshotRequest,
} from "@anlg/plugin-capture";
import type { CaptureAction } from "@anlg/plugin-shortcut";

export type CapturePhase = CaptureStatus["phase"];

/** The settings a capture request is built from. */
export type CaptureSettings = {
  copy: boolean;
  saveToFolder: boolean;
  /** Empty is the user's Downloads. */
  folder: string;
  showCard: boolean;
  openEditor: boolean;
  imageFormat: string;
  showCursor: boolean;
  recordFps: number;
  /** Share of the screen's pixels a movie keeps, 0.25 to 1. */
  recordScale?: number;
  /** A movie's height at most; 0 for the screen's own. */
  recordMaxHeight?: number;
  recordCodec?: string;
  recordCursor: boolean;
  microphone: boolean;
  systemAudio: boolean;
  countdown: number;
  gifFps: number;
  gifMaxWidth: number;
  camera?: boolean;
  /** Keep the camera and the sounds apart too, for the editor. */
  separateTracks?: boolean;
  /** Keep the shortcuts used, for the editor to show. */
  recordKeys?: boolean;
  /** The modifiers that draw while held during a recording. */
  drawKeys?: string[];
  /** The selector has the bar that switches between kinds of capture. */
  bar?: boolean;
  /** A screenshot's area stays up to be adjusted before it is taken. */
  adjustArea?: boolean;
};

/** What the flow needs from the app; each throws on failure. */
export type CaptureDeps = {
  plugin: {
    status: () => Promise<CaptureStatus>;
    screenRecording: () => Promise<string>;
    requestScreenRecording: () => Promise<boolean>;
    screenshot: (request: ScreenshotRequest) => Promise<CaptureOutcome>;
    startRecording: (request: RecordingRequest) => Promise<RecordingStart>;
    stopRecording: () => Promise<CaptureOutcome>;
    cancelRecording: () => Promise<void>;
    listCaptures: () => Promise<CaptureEntry[]>;
  };
  settings: () => CaptureSettings;
  /** Keeps the bar's switches as the user left them. */
  saveOptions: (options: RecordingOptions) => void;
  labels: (kind: "screenshot" | "recording") => CaptureLabels;
  microphoneAuthorized: () => Promise<boolean>;
  /** Whether a Librelog window is in front. */
  frontmost: () => Promise<boolean>;
  openEditor: (id: string) => Promise<void>;
  openFile: (path: string) => Promise<void>;
  notify: {
    /** A capture finished while no card shows it and Librelog is in front. */
    captured: (entry: CaptureEntry, copied: boolean) => void;
    screenRecordingDenied: () => void;
    needsRestart: () => void;
    microphoneDenied: () => void;
    error: (error: unknown) => void;
  };
  onPhase: (phase: CapturePhase) => void;
};

/** The plugin's answer while a selector or recording is already up. */
export const BUSY = "A capture is already running.";
const NOT_RECORDING = "No recording is running.";

function messageOf(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

const MODES = {
  area: "area",
  fullscreen: "fullscreen",
  window: "window",
} as const;

export const COUNTDOWNS = [0, 3, 5, 10];

export function screenshotRequest(
  mode: ScreenshotRequest["mode"],
  settings: CaptureSettings,
  labels: CaptureLabels,
): ScreenshotRequest {
  return {
    mode,
    format: settings.imageFormat === "jpeg" ? "jpeg" : "png",
    showCursor: settings.showCursor,
    copy: settings.copy,
    saveDir: settings.saveToFolder ? settings.folder : null,
    folder: settings.folder || null,
    showCard: settings.showCard,
    labels,
    bar: settings.bar ?? false,
    adjust: settings.adjustArea ?? false,
  };
}

export function recordingRequest(
  output: RecordingOutput,
  settings: CaptureSettings,
  labels: CaptureLabels,
): RecordingRequest {
  return {
    mode: "area",
    output,
    fps: settings.recordFps === 60 ? 60 : 30,
    ...recordingQuality(settings),
    showCursor: settings.recordCursor,
    microphone: settings.microphone,
    systemAudio: settings.systemAudio,
    countdownS: COUNTDOWNS.includes(settings.countdown)
      ? settings.countdown
      : 0,
    camera: settings.camera ?? false,
    separateTracks: settings.separateTracks ?? false,
    recordKeys: settings.recordKeys ?? false,
    drawKeys: settings.drawKeys ?? [],
    bar: settings.bar ?? false,
    gifFps: settings.gifFps,
    gifMaxWidth: settings.gifMaxWidth,
    copy: settings.copy,
    saveDir: settings.saveToFolder ? settings.folder : null,
    folder: settings.folder || null,
    showCard: settings.showCard,
    labels,
  };
}

/**
 * One capture at a time, driven by the shortcuts, the plugin's events and
 * its status. Every failure ends where the plugin says it stands.
 */
export function createCaptureFlow(deps: CaptureDeps) {
  let phase: CapturePhase = "idle";
  // A recording's selector or countdown is up: `startRecording` has not
  // resolved yet.
  let recordingSelector = false;

  // Read through a call: events change the phase while a command awaits.
  const now = () => phase;
  const set = (next: CapturePhase) => {
    phase = next;
    deps.onPhase(next);
  };

  async function screenRecordingAllowed() {
    let access = await deps.plugin.screenRecording();
    if (access === "not_determined") {
      await deps.plugin.requestScreenRecording();
      access = await deps.plugin.screenRecording();
    }
    if (access === "granted") return true;
    if (access === "needs_restart") deps.notify.needsRestart();
    else deps.notify.screenRecordingDenied();
    return false;
  }

  /** Reports a failure (but not a press the plugin was too busy for) and resyncs. */
  async function failed(error: unknown) {
    const message = messageOf(error);
    if (message !== BUSY && message !== NOT_RECORDING) deps.notify.error(error);
    await recover();
  }

  async function screenshot(mode: ScreenshotRequest["mode"]): Promise<void> {
    if (phase !== "idle") return;
    set("selecting");
    try {
      if (!(await screenRecordingAllowed())) return set("idle");
      const outcome = await deps.plugin.screenshot(
        screenshotRequest(mode, deps.settings(), deps.labels("screenshot")),
      );
      if (outcome.status === "switched") {
        return await startRecording(outcome.to === "gif" ? "gif" : "mp4");
      }
      // `captured` arrives as an event.
      if (now() === "selecting") set("idle");
    } catch (error) {
      await failed(error);
    }
  }

  async function startRecording(output: RecordingOutput): Promise<void> {
    set("selecting");
    try {
      if (!(await screenRecordingAllowed())) return set("idle");
      let settings = deps.settings();
      if (settings.microphone && !(await deps.microphoneAuthorized())) {
        if (!settings.bar) {
          deps.notify.microphoneDenied();
          return set("idle");
        }
        // The bar shows it off, and asks for the permission when it is
        // turned on.
        settings = { ...settings, microphone: false };
      }
      recordingSelector = true;
      const started = await deps.plugin
        .startRecording(
          recordingRequest(output, settings, deps.labels("recording")),
        )
        .finally(() => (recordingSelector = false));
      if (started.status === "switched") {
        set("idle");
        return await screenshot("area");
      }
      if (started.status === "recording" && started.options) {
        deps.saveOptions(started.options);
      }
      set(started.status === "recording" ? "recording" : "idle");
    } catch (error) {
      await failed(error);
    }
  }

  async function cancelRecording() {
    try {
      await deps.plugin.cancelRecording();
    } catch (error) {
      await failed(error);
    }
  }

  async function stopRecording() {
    set("finishing");
    try {
      await deps.plugin.stopRecording();
      // `captured` arrives as an event.
      if (now() === "finishing") set("idle");
    } catch (error) {
      await failed(error);
    }
  }

  async function record(output: RecordingOutput) {
    if (phase === "recording") return stopRecording();
    if (phase === "idle") return startRecording(output);
    // Pressed again over its own selector or countdown: never mind.
    if (recordingSelector) return cancelRecording();
    // A screenshot's selector or a recording being finished: wait for it.
  }

  async function onShortcut(action: CaptureAction) {
    switch (action) {
      case "area":
      case "fullscreen":
      case "window":
        return screenshot(MODES[action]);
      case "record":
        return record("mp4");
      case "gif":
        return record("gif");
    }
  }

  /** Puts the flow where the plugin says the capture is. */
  async function recover() {
    try {
      set((await deps.plugin.status()).phase);
    } catch (error) {
      console.error("[capture] status", error);
      set("idle");
    }
  }

  async function captured(entry: CaptureEntry) {
    // The plugin is done with it, whether or not its command has returned.
    set("idle");
    const settings = deps.settings();
    if (settings.openEditor && entry.kind === "screenshot") {
      await deps.openEditor(entry.id);
      return;
    }
    if (!settings.showCard && (await deps.frontmost())) {
      deps.notify.captured(entry, settings.copy);
    }
  }

  async function cardAction(id: string, action: "edit" | "open") {
    if (action === "edit") return deps.openEditor(id);
    const entry = (await deps.plugin.listCaptures()).find(
      (candidate) => candidate.id === id,
    );
    if (entry) await deps.openFile(entry.path);
  }

  async function onEvent(event: CaptureEvent) {
    try {
      switch (event.type) {
        case "captured":
          return await captured(event.entry);
        case "recordingStarted":
          return set("recording");
        case "recordingStopped":
          return set(event.reason === "discarded" ? "idle" : "finishing");
        case "failed":
          return await failed(new Error(event.message));
        case "cardAction":
          return await cardAction(event.id, event.action);
      }
    } catch (error) {
      deps.notify.error(error);
    }
  }

  return {
    onShortcut,
    onEvent,
    recover,
    get phase() {
      return phase;
    },
  };
}

/** The movie's scale, height and codec from Settings, as the plugin takes them. */
export function recordingQuality(settings: {
  recordScale?: number;
  recordMaxHeight?: number;
  recordCodec?: string;
}): Pick<RecordingRequest, "scale" | "maxHeight" | "codec"> {
  const scale = settings.recordScale ?? 1;
  const maxHeight = settings.recordMaxHeight ?? 0;
  return {
    scale: scale > 0 && scale < 1 ? Math.max(scale, 0.25) : null,
    maxHeight: maxHeight > 0 ? maxHeight : null,
    codec: settings.recordCodec === "hevc" ? "hevc" : "h264",
  };
}
