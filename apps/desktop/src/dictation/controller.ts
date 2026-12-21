import { t } from "@lingui/core/macro";

export type DictationPhase = "idle" | "starting" | "recording" | "transcribing";

const MAX_PENDING_JOBS = 5;

/** A transcript and what made it. */
type Transcript = {
  text: string;
  provider: string | null;
  model: string | null;
  language: string | null;
};

type Recording = {
  filePath: string;
  durationMs: number;
  /** The live preview's final transcript, when it has one. */
  transcript?: Transcript | null;
  /** "none" when it holds nothing worth transcribing. */
  speech?: "none" | "detected" | "unconfirmed";
};

/** The step a failed dictation stopped at, and what it threw. */
export type DictationFailure = {
  step: "start" | "transcribe" | "refine" | "insert";
  error: unknown;
};

/** Nothing worth typing was heard, so the dictation ends quietly. */
export class NothingHeard extends Error {
  constructor() {
    super(t`No speech detected. Please try again.`);
  }
}

type Capture<Context, Request> = {
  /** What asked for this capture beside its shortcut, such as the CLI. */
  request: Request | undefined;
  accepted: boolean;
  abort: AbortController;
  createdAt: string;
  /** What `start` resolved, once the microphone is open. */
  opened: { context: Context } | null;
  released: boolean;
  /** Typed as heard, without any of `refine`'s processing. */
  raw: boolean;
  operation: Promise<void>;
  ended: Promise<void>;
  end: () => void;
};

type Job<Context> = {
  id: string;
  createdAt: string;
  context: Context;
  abort: AbortController;
  recording: Promise<Recording>;
  raw: boolean;
};

/**
 * One capture at a time feeds a FIFO of accepted jobs, each transcribed and
 * inserted in the order it was made. Neither starting nor cancelling a
 * capture touches the jobs already accepted.
 */
export class DictationController<Context, Request = never> {
  private capture: Capture<Context, Request> | null = null;
  private jobs: Job<Context>[] = [];
  private queue: Promise<void> = Promise.resolve();
  private outcome: "completed" | "failed" | "cancelled" = "failed";
  private failure: DictationFailure | null = null;

  constructor(
    private readonly dependencies: {
      /** Opens the microphone; resolves what its job carries to `onJobFinished`. */
      start: (
        signal: AbortSignal,
        request: Request | undefined,
      ) => Promise<Context>;
      stop: () => Promise<Recording>;
      cancel: () => Promise<void>;
      transcribe: (
        recording: Recording,
        signal: AbortSignal,
        context: Context,
      ) => Promise<Transcript>;
      /**
       * What to type for a transcript, and whether it rewrites the selection
       * the dictation started over. Throws when nothing should be typed,
       * `NothingHeard` when that is not a failure. Without it, the transcript
       * is typed as heard.
       */
      refine?: (
        text: string,
        context: Context,
        signal: AbortSignal,
      ) => Promise<{ text: string; edit: boolean }>;
      /**
       * What a raw job types instead of `refine`'s text: the transcript as
       * heard, without the stop phrase that ended it. Without it, the
       * transcript as it is.
       */
      asHeard?: (text: string, context: Context) => Promise<string>;
      /** Resolves what was typed, when that differs from `text`. */
      insert: (
        text: string,
        target: { context: Context; edit: boolean },
      ) => Promise<string | void>;
      discard: (path: string) => Promise<void>;
      /**
       * Once per accepted job, before its recording is discarded. Resolves
       * whether it took the recording file, which is then left alone.
       */
      onJobFinished: (job: {
        id: string;
        createdAt: string;
        durationMs: number;
        context: Context;
        provider: string | null;
        model: string | null;
        language: string | null;
        rawText: string;
        finalText: string;
        inserted: boolean;
        cancelled: boolean;
        audioPath: string | null;
        error: string | null;
        raw: boolean;
        /** How long transcribing, then processing, took; null when skipped. */
        transcribeMs: number | null;
        refineMs: number | null;
      }) => Promise<{ claimedAudio: boolean }>;
      onStatus: (
        status: {
          phase: DictationPhase;
          capturing: boolean;
          pending: number;
        },
        outcome: "completed" | "failed" | "cancelled",
        /** Why the outcome is "failed", when a step failed. */
        failure: DictationFailure | null,
      ) => void;
      onTranscript: (text: string) => void;
      /** A capture ended without a job: cancelled, or it failed to start. */
      onCaptureDropped?: (request: Request | undefined) => void;
      onError: (error: unknown) => void;
      /**
       * While text may not be inserted, resolves once it may again, or once
       * `signal` aborts; null when it may be inserted now.
       */
      insertionPaused?: (signal: AbortSignal) => Promise<void> | null;
    },
  ) {}

  /** What the capture in progress was started for. */
  get captureRequest() {
    return this.capture?.request;
  }

  /**
   * Starts a capture; the shortcut's mode has already decided this press
   * starts one. A capture released while its microphone was still opening
   * goes on instead, as a quick double tap asks.
   */
  press({ raw = false, request }: { raw?: boolean; request?: Request } = {}) {
    if (this.capture) {
      if (!this.capture.opened) this.capture.released = false;
      return;
    }
    if (this.jobs.length >= MAX_PENDING_JOBS) {
      this.dependencies.onError(
        new Error(
          t`Too many dictations are waiting to be transcribed. Try again when one finishes.`,
        ),
      );
      // What asked for it, such as the CLI, would otherwise wait for good.
      this.dependencies.onCaptureDropped?.(request);
      return;
    }
    let end!: () => void;
    const ended = new Promise<void>((resolve) => {
      end = resolve;
    });
    const capture: Capture<Context, Request> = {
      request,
      accepted: false,
      abort: new AbortController(),
      createdAt: new Date().toISOString(),
      opened: null,
      released: false,
      raw,
      operation: Promise.resolve(),
      ended,
      end,
    };
    this.capture = capture;
    this.emit();
    capture.operation = this.start(capture);
  }

  release() {
    if (this.capture) this.stopCapture(this.capture);
  }

  /** Cancels the capture in progress; accepted jobs carry on. */
  cancelCapture() {
    const capture = this.capture;
    if (!capture) return Promise.resolve();
    if (!capture.abort.signal.aborted) {
      capture.abort.abort();
      this.outcome = "cancelled";
      // A starting capture cancels itself once the microphone has opened.
      if (capture.opened) {
        capture.operation = this.dependencies
          .cancel()
          .catch(this.dependencies.onError)
          .finally(() => this.endCapture(capture));
      }
    }
    return capture.operation;
  }

  /** Cancels the capture in progress and every accepted job. */
  async cancel() {
    for (const job of this.jobs) job.abort.abort();
    await this.cancelCapture();
    await this.queue;
  }

  private emit() {
    const capture = this.capture;
    this.dependencies.onStatus(
      {
        phase: capture
          ? capture.opened
            ? "recording"
            : "starting"
          : this.jobs.length
            ? "transcribing"
            : "idle",
        capturing: capture !== null,
        pending: this.jobs.length,
      },
      this.outcome,
      this.outcome === "failed" ? this.failure : null,
    );
  }

  private endCapture(capture: Capture<Context, Request>) {
    capture.end();
    if (this.capture !== capture) return;
    this.capture = null;
    if (!capture.accepted)
      this.dependencies.onCaptureDropped?.(capture.request);
    this.emit();
  }

  private stopCapture(capture: Capture<Context, Request>) {
    if (this.capture !== capture || capture.abort.signal.aborted) return;
    if (capture.opened) this.accept(capture, capture.opened.context);
    else capture.released = true;
  }

  private async start(capture: Capture<Context, Request>) {
    let context: Context;
    try {
      context = await this.dependencies.start(
        capture.abort.signal,
        capture.request,
      );
    } catch (error) {
      // A rejected start never owns the recorder (chat may already be using it).
      if (!capture.abort.signal.aborted) {
        this.outcome = "failed";
        this.failure = { step: "start", error };
        this.dependencies.onError(error);
      }
      this.endCapture(capture);
      return;
    }
    if (capture.abort.signal.aborted) {
      await this.dependencies.cancel().catch(this.dependencies.onError);
      this.endCapture(capture);
      return;
    }
    // No time limit: a capture records until it is stopped or cancelled.
    capture.opened = { context };
    this.emit();
    if (capture.released) this.accept(capture, context);
  }

  private accept(capture: Capture<Context, Request>, context: Context) {
    const recording = this.dependencies.stop();
    recording.catch(() => {});
    const job: Job<Context> = {
      id: crypto.randomUUID(),
      createdAt: capture.createdAt,
      context,
      abort: new AbortController(),
      recording,
      raw: capture.raw,
    };
    this.jobs.push(job);
    capture.accepted = true;
    this.endCapture(capture);
    this.queue = this.queue.then(() => this.process(job));
  }

  private async asHeard(text: string, job: Job<Context>) {
    if (!job.raw || !this.dependencies.asHeard) return text;
    const heard = (await this.dependencies.asHeard(text, job.context)).trim();
    if (!heard) throw new NothingHeard();
    return heard;
  }

  private async process(job: Job<Context>) {
    const { signal } = job.abort;
    let audioPath: string | null = null;
    let durationMs = 0;
    let transcript: Transcript | null = null;
    let finalText: string | null = null;
    let inserted = false;
    let error: string | null = null;
    let silent = false;
    let step: DictationFailure["step"] = "transcribe";
    let failure: DictationFailure | null = null;
    let transcribeMs: number | null = null;
    let refineMs: number | null = null;
    try {
      const recorded = await job.recording;
      audioPath = recorded.filePath;
      durationMs = recorded.durationMs;
      signal.throwIfAborted();
      // Models invent text for audio without speech, so it never reaches one.
      if (recorded.speech !== "none") {
        const transcribing = performance.now();
        const made =
          recorded.transcript ??
          (await this.dependencies.transcribe(recorded, signal, job.context));
        if (!recorded.transcript)
          transcribeMs = Math.round(performance.now() - transcribing);
        transcript = { ...made, text: made.text.trim() };
        signal.throwIfAborted();
      }
      if (!transcript?.text) throw new NothingHeard();
      step = "refine";
      const refining = performance.now();
      const refined =
        this.dependencies.refine && !job.raw
          ? await this.dependencies.refine(transcript.text, job.context, signal)
          : { text: await this.asHeard(transcript.text, job), edit: false };
      finalText = refined.text;
      if (this.dependencies.refine && !job.raw)
        refineMs = Math.round(performance.now() - refining);
      signal.throwIfAborted();
      // Pasting while a capture is held would type through its shortcut keys
      // or end it, so the text waits for the capture to finish, and for
      // anything else that pauses insertions.
      for (;;) {
        const paused = this.capture
          ? this.capture.ended
          : this.dependencies.insertionPaused?.(signal);
        if (!paused) break;
        await paused;
        signal.throwIfAborted();
      }
      signal.throwIfAborted();
      this.dependencies.onTranscript(refined.text);
      step = "insert";
      finalText =
        (await this.dependencies.insert(refined.text, {
          context: job.context,
          edit: refined.edit,
        })) || refined.text;
      inserted = true;
    } catch (caught) {
      if (signal.aborted) {
        error = t`Dictation cancelled.`;
      } else if (caught instanceof NothingHeard) {
        silent = true;
      } else {
        error = caught instanceof Error ? caught.message : String(caught);
        failure = { step, error: caught };
        this.dependencies.onError(caught);
      }
    }
    // Nothing heard is not a failure: the HUD goes away as if cancelled.
    this.outcome = inserted
      ? "completed"
      : signal.aborted || silent
        ? "cancelled"
        : "failed";
    this.failure = failure;
    let claimedAudio = false;
    try {
      ({ claimedAudio } = await this.dependencies.onJobFinished({
        id: job.id,
        createdAt: job.createdAt,
        durationMs,
        context: job.context,
        provider: transcript?.provider ?? null,
        model: transcript?.model ?? null,
        language: transcript?.language ?? null,
        rawText: transcript?.text ?? "",
        finalText: finalText ?? transcript?.text ?? "",
        inserted,
        cancelled: signal.aborted,
        audioPath,
        error,
        raw: job.raw,
        transcribeMs,
        refineMs,
      }));
    } catch (caught) {
      this.dependencies.onError(caught);
    }
    if (audioPath && !claimedAudio) {
      await this.dependencies
        .discard(audioPath)
        .catch(this.dependencies.onError);
    }
    this.jobs.splice(this.jobs.indexOf(job), 1);
    this.emit();
  }
}
