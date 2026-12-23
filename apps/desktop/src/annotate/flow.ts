import type {
  AnnotateEvent,
  Finalized,
  Started,
  Status,
  Stopped,
  TranscriptInput,
  VideoImport,
} from "@anlg/plugin-annotate";

export type AnnotatePhase =
  | "idle"
  | "starting"
  | "recording"
  | "finishing"
  | "transcribing";

/** What the flow needs from the app; each throws on failure. */
export type AnnotateDeps = {
  plugin: {
    status: () => Promise<Status>;
    screenRecording: () => Promise<string>;
    requestScreenRecording: () => Promise<boolean>;
    /** Without `narrate` the microphone stays closed. */
    start: (narrate: boolean) => Promise<Started>;
    /** Reads a ready video as a stopped recording. */
    importVideo: (video: VideoImport) => Promise<Stopped>;
    stop: () => Promise<Stopped>;
    finalize: (
      id: string,
      transcript: TranscriptInput | null,
    ) => Promise<Finalized>;
    cancel: () => Promise<void>;
    setInkMode: (mode: "off" | "hover") => Promise<void>;
    /** Drawing on or off, as the capsule's pen. */
    togglePen: () => Promise<void>;
    latest: () => Promise<Finalized | null>;
  };
  microphoneAuthorized: () => Promise<boolean>;
  /** An area or a window is picked before it records, in a selector. */
  picksFirst: () => boolean;
  /** The narration's words, or null when nothing was heard. */
  transcribe: (audioPath: string) => Promise<TranscriptInput | null>;
  /**
   * Starts loading the local model the narration is transcribed with and
   * keeps it loaded until the returned release; never waits for the load.
   */
  holdModel: () => () => void;
  copy: (text: string) => Promise<void>;
  /** Pastes into the frontmost app. */
  insert: (text: string) => Promise<void>;
  /** An annotation went into the frontmost app, which still is in front. */
  onPasted: (finalized: Finalized) => void;
  sleep: (ms: number) => Promise<void>;
  /** Tells the shortcut whether a recording runs. */
  setRecording: (recording: boolean) => Promise<void>;
  notify: {
    ready: (finalized: Finalized) => void;
    screenRecordingDenied: () => void;
    needsRestart: () => void;
    /** The screen records without narration. */
    microphoneDenied: () => void;
    /**
     * The narration's microphone stopped or did not open (`heard` false),
     * or records again; the screen records either way.
     */
    narration: (heard: boolean) => void;
    transcriptionFailed: (error: unknown) => void;
    /** The narration waits for another recording's local transcription. */
    transcriptionWaiting: () => void;
    nothingToPaste: () => void;
    /** A video can't be read while an annotation is under way. */
    busy: () => void;
    /** Paste last waited for the annotation being prepared and gave up. */
    stillPreparing: () => void;
    error: (error: unknown) => void;
  };
  onPhase: (phase: AnnotatePhase) => void;
};

/** Hex pauses this long between the image path and the text. */
export const PASTE_GAP_MS = 160;
/**
 * How long paste last waits for an annotation still being prepared, while
 * the capsule shows it is: past this the user has likely moved on, and a
 * late paste would land wherever the focus went.
 */
export const PASTE_WAIT_MS = 30_000;

const NOT_RECORDING = "No annotation is recording.";
const CANCELLED = "The annotation was cancelled.";
/** Batch transcription's answer for audio without speech. */
export const NO_SPEECH = "No speech was detected in the audio.";
/**
 * The local model server's answer once it has kept the narration waiting
 * for another recording's transcription, such as a meeting's that just
 * stopped.
 */
export const TRANSCRIPTION_BUSY =
  "Local transcription is busy with another recording. Try again when it finishes.";
/** Each try already waits about 30 s at the server: a few minutes in all. */
export const BUSY_RETRY_MS = 15_000;
const BUSY_RETRIES = 6;

function messageOf(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

/** Milliseconds since `start`, for the timings the log keeps. */
function since(start: number) {
  return Math.round(performance.now() - start);
}

/**
 * A path as Terminal's drag and drop types it: spaces and the shell's
 * special characters behind a backslash, which terminal agents such as
 * Claude Code read as one path to attach. A Windows path is quoted instead,
 * as Windows Terminal does.
 */
export function shellEscapePath(path: string) {
  if (/^([A-Za-z]:|\\)\\/.test(path)) {
    return /^[\w:.\\-]+$/.test(path) ? path : `"${path}"`;
  }
  return path.replace(/[\s!"#$&'()*,;<=>?[\\\]^`{|}~]/gu, "\\$&");
}

/**
 * The microphone a narration records: the one a meeting is recording, so
 * both hear the same voice even when the meeting fell back to another input
 * or replaced a Bluetooth default with a wired one; otherwise the chosen one.
 */
export async function narrationMicrophone(
  meeting: () => Promise<string | null>,
  chosen: string | null,
) {
  const recording = await meeting().catch(() => null);
  return recording ?? chosen;
}

/**
 * One annotation at a time, driven by the shortcut, the capsule's events
 * and the plugin's status. Every failure ends back at idle.
 */
export function createAnnotateFlow(deps: AnnotateDeps) {
  let phase: AnnotatePhase = "idle";
  // The stopped recording being transcribed and finalized.
  let finishing: string | null = null;
  // A stop pressed while the recording was still starting.
  let stopWhenStarted = false;
  // The transcript of a recording whose finalize is retried once.
  let heard: { id: string; transcript: TranscriptInput | null } | null = null;
  // When the annotation being prepared was stopped, for the log.
  let stoppedAt = performance.now();
  // Lets the local model go idle again once the annotation is done.
  let releaseModel: (() => void) | null = null;
  const holdModel = () => {
    releaseModel ??= deps.holdModel();
  };
  // The annotation being prepared, from its stop until it is finalized
  // (null when it failed or was discarded), for paste last to wait on.
  let preparing: {
    done: Promise<Finalized | null>;
    settle: (finalized: Finalized | null) => void;
  } | null = null;

  const beginPreparing = () => {
    if (!preparing) {
      let settle: (finalized: Finalized | null) => void = () => {};
      const done = new Promise<Finalized | null>((resolve) => {
        settle = resolve;
      });
      preparing = { done, settle };
    }
    return preparing;
  };
  const endPreparing = (finalized: Finalized | null) => {
    preparing?.settle(finalized);
    preparing = null;
  };

  const set = (next: AnnotatePhase) => {
    phase = next;
    deps.onPhase(next);
  };
  const quietly = (work: Promise<unknown>) =>
    work.catch((error) => console.error("[annotate]", error));

  const toIdle = () => {
    releaseModel?.();
    releaseModel = null;
    endPreparing(null);
    finishing = null;
    stopWhenStarted = false;
    set("idle");
    void quietly(deps.setRecording(false));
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

  async function start() {
    if (phase !== "idle") {
      // The shortcut took this press for a start; it is not one. While the
      // selector is up it takes the selector down.
      if (phase === "starting" && deps.picksFirst()) {
        void quietly(deps.plugin.cancel());
      }
      void quietly(deps.setRecording(phase === "recording"));
      return;
    }
    set("starting");
    try {
      if (!(await screenRecordingAllowed())) return toIdle();
      // Without the microphone the screen and the ink are still worth having.
      const narrate = await deps.microphoneAuthorized();
      if (!narrate) deps.notify.microphoneDenied();
      // Loads while it records, so the narration is transcribed at once.
      holdModel();
      const started = await deps.plugin.start(narrate);
      if (narrate && !started.narration) deps.notify.narration(false);
      set("recording");
      await quietly(deps.setRecording(true));
    } catch (error) {
      if (messageOf(error) !== CANCELLED) deps.notify.error(error);
      await recover();
      return;
    }
    if (stopWhenStarted) {
      stopWhenStarted = false;
      await stop();
    }
  }

  /** Makes an annotation of a ready video, as if it had just been recorded. */
  async function importVideo(video: VideoImport) {
    if (phase !== "idle") return deps.notify.busy();
    set("finishing");
    beginPreparing();
    stoppedAt = performance.now();
    holdModel();
    let stopped: Stopped;
    try {
      stopped = await deps.plugin.importVideo(video);
    } catch (error) {
      if (messageOf(error) !== CANCELLED) deps.notify.error(error);
      // Something else may be recording that this flow lost track of.
      return recover();
    }
    await finish(stopped);
  }

  async function transcribe(stopped: Stopped) {
    if (heard?.id === stopped.id) return heard.transcript;
    let transcript: TranscriptInput | null = null;
    for (let busy = 0; stopped.audioPath; busy++) {
      try {
        transcript = await deps.transcribe(stopped.audioPath);
        break;
      } catch (error) {
        const message = messageOf(error);
        if (message.includes(TRANSCRIPTION_BUSY) && busy < BUSY_RETRIES) {
          if (busy === 0) deps.notify.transcriptionWaiting();
          await deps.sleep(BUSY_RETRY_MS);
          continue;
        }
        // The bundle is still worth having: frames and ink, without words.
        if (message !== NO_SPEECH) deps.notify.transcriptionFailed(error);
        break;
      }
    }
    heard = { id: stopped.id, transcript };
    return transcript;
  }

  async function finish(stopped: Stopped) {
    if (finishing === stopped.id) return;
    finishing = stopped.id;
    beginPreparing();
    set("transcribing");
    void quietly(deps.setRecording(false));
    const transcribing = performance.now();
    const transcript = await transcribe(stopped);
    console.info(
      `[annotate] ${stopped.id} transcribed in ${since(transcribing)} ms (${stopped.durationMs} ms of narration, ${transcript ? "words" : "no words"})`,
    );
    try {
      const finalizing = performance.now();
      const finalized = await deps.plugin.finalize(stopped.id, transcript);
      heard = null;
      console.info(
        `[annotate] ${stopped.id} finalized in ${since(finalizing)} ms, ready ${since(stoppedAt)} ms after the stop`,
      );
      // Before paste last may use the clipboard to paste it.
      await quietly(deps.copy(finalized.summary));
      endPreparing(finalized);
      deps.notify.ready(finalized);
      toIdle();
    } catch (error) {
      if (messageOf(error) === CANCELLED) return toIdle();
      // The plugin keeps a recording whose finalize failed for one retry.
      finishing = null;
      const status = await deps.plugin.status().catch(() => null);
      if (status?.phase === "finishing" && status.stopped?.id === stopped.id) {
        console.error("[annotate] finalize, retrying", error);
        return finish(status.stopped);
      }
      heard = null;
      deps.notify.error(error);
      toIdle();
    }
  }

  async function stop() {
    if (phase === "starting") {
      stopWhenStarted = true;
      return;
    }
    if (phase !== "recording") return;
    set("finishing");
    beginPreparing();
    stoppedAt = performance.now();
    let stopped: Stopped;
    try {
      stopped = await deps.plugin.stop();
      console.info(
        `[annotate] ${stopped.id} stopped in ${since(stoppedAt)} ms`,
      );
    } catch (error) {
      const message = messageOf(error);
      if (message !== NOT_RECORDING && message !== CANCELLED) {
        deps.notify.error(error);
      }
      // The capsule's stop or discard got there first: the plugin knows
      // where it stands.
      return recover();
    }
    await finish(stopped);
  }

  /** Puts the flow where the plugin says the session is. */
  async function recover() {
    try {
      const status = await deps.plugin.status();
      if (status.phase === "recording") {
        holdModel();
        // Nothing is being prepared: paste last must not wait on it.
        endPreparing(null);
        set("recording");
        await quietly(deps.setRecording(true));
      } else if (status.phase === "finishing" && status.stopped) {
        if (finishing !== status.stopped.id) stoppedAt = performance.now();
        holdModel();
        await finish(status.stopped);
      } else if (status.phase === "idle") {
        toIdle();
      }
    } catch (error) {
      console.error("[annotate] status", error);
      toIdle();
    }
  }

  async function onEvent(event: AnnotateEvent) {
    switch (event.type) {
      case "stopped":
        if (finishing !== event.stopped.id) stoppedAt = performance.now();
        return finish(event.stopped);
      case "discarded":
        return toIdle();
      case "ink":
        return;
      case "narration":
        if (phase === "starting" || phase === "recording") {
          deps.notify.narration(event.heard);
        }
        return;
      case "failed":
        deps.notify.error(new Error(event.message));
        return recover();
    }
  }

  async function ink(on: boolean) {
    if (phase !== "recording") return;
    await quietly(deps.plugin.setInkMode(on ? "hover" : "off"));
  }

  async function pen() {
    if (phase !== "recording") return;
    await quietly(deps.plugin.togglePen());
  }

  async function onShortcut(
    type: "start" | "stop" | "inkOn" | "inkOff" | "escape" | "pen",
  ) {
    switch (type) {
      case "start":
        return start();
      case "stop":
        return stop();
      case "inkOn":
        return ink(true);
      case "inkOff":
      case "escape":
        return ink(false);
      case "pen":
        return pen();
    }
  }

  /**
   * The annotation being prepared, if any: also one the capsule stopped
   * whose event has not arrived yet, and one the plugin finishes while this
   * flow lost track of it, which it then takes back up rather than paste
   * the one before.
   */
  async function beingPrepared() {
    if (preparing) return preparing;
    const status = await deps.plugin.status();
    if (status.phase !== "finishing") return null;
    const waiting = beginPreparing();
    if (phase === "idle" && status.stopped) {
      console.warn(
        `[annotate] ${status.stopped.id} was stopped without this flow; preparing it now`,
      );
      void recover();
    }
    return waiting;
  }

  /**
   * The newest annotation into the frontmost app: its image's path, then
   * its text. One still being prepared is waited for, never skipped for the
   * one before it.
   */
  async function pasteLast() {
    const pressed = performance.now();
    try {
      const waiting = await beingPrepared();
      if (waiting) {
        console.info(
          "[annotate] paste last waits for the annotation being prepared",
        );
        const ready = await Promise.race([
          waiting.done,
          deps.sleep(PASTE_WAIT_MS).then(() => undefined),
        ]);
        if (ready === undefined) {
          console.warn(
            `[annotate] paste last gave up after ${since(pressed)} ms`,
          );
          return deps.notify.stillPreparing();
        }
        // Its failure or discard was already told.
        if (ready === null) return;
        return await paste(ready, pressed);
      }
      const latest = await deps.plugin.latest();
      if (!latest) return deps.notify.nothingToPaste();
      await paste(latest, pressed);
    } catch (error) {
      deps.notify.error(error);
    }
  }

  async function paste(finalized: Finalized, pressed = performance.now()) {
    const waited = since(pressed);
    await deps.insert(shellEscapePath(finalized.contactSheet));
    await deps.sleep(PASTE_GAP_MS);
    await deps.insert(finalized.summary);
    deps.onPasted(finalized);
    console.info(
      `[annotate] ${finalized.id} pasted in ${since(pressed)} ms (${waited} ms waiting for it)`,
    );
  }

  return {
    start,
    stop,
    importVideo,
    recover,
    onEvent,
    onShortcut,
    pasteLast,
    paste,
    get phase() {
      return phase;
    },
  };
}
