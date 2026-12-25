import { t } from "@lingui/core/macro";

import {
  commands as dictation,
  type DictationAttached,
  type DictationControlCommand,
  type DictationEffect,
  type DictationEvent,
  type DictationKind,
  type DictationPhase,
  type DictationStatus,
  type DictationStep,
  type DictationTarget,
  type DictationTranscript,
  type Press,
  type StopPhrase,
} from "@anlg/plugin-dictation";

export type { DictationPhase };

type Recording = {
  filePath: string;
  durationMs: number;
  /** The live preview's final transcript, when it has one. */
  transcript?: DictationTranscript | null;
  /** "none" when it holds nothing worth transcribing. */
  speech?: "none" | "detected" | "unconfirmed";
};

/** The step a failed dictation stopped at, and what it threw. */
export type DictationFailure = { step: DictationStep; error: unknown };

/** Nothing worth typing was heard, so the dictation ends quietly. */
export class NothingHeard extends Error {
  constructor() {
    super(t`No speech detected. Please try again.`);
  }
}

type PressOptions<Request> = {
  kind?: DictationKind;
  /** It records until the next press, so its stop phrase may end it. */
  handsFree?: boolean;
  /** A shortcut asked for it, not the CLI. */
  byShortcut?: boolean;
  /** What asked for this capture beside its shortcut, such as the CLI. */
  request?: Request;
};

type Dependencies<Context, Request> = {
  /** Resolves once this controller may take over; see `attach`. */
  attach: () => Promise<DictationAttached>;
  /**
   * What an earlier window left under way, such as one that reloaded; the
   * first press waits until its recorder is free again.
   */
  onOrphans?: (attached: DictationAttached) => Promise<void>;
  /** Opens the microphone; resolves what its job carries to `onJobFinished`. */
  start: (
    signal: AbortSignal,
    press: Press,
    request: Request | undefined,
  ) => Promise<Context>;
  /** `phrase` is what ended it by voice. */
  stop: (phrase: StopPhrase | null) => Promise<Recording>;
  cancel: () => Promise<void>;
  transcribe: (
    recording: Recording,
    signal: AbortSignal,
    context: Context,
  ) => Promise<DictationTranscript>;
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
    /** Its audio goes to the history though it was cancelled. */
    keepAudio: boolean;
    audioPath: string | null;
    error: string | null;
    raw: boolean;
    /** How long transcribing, then processing, took; null when skipped. */
    transcribeMs: number | null;
    refineMs: number | null;
  }) => Promise<{ claimedAudio: boolean }>;
  onStatus: (
    status: { phase: DictationPhase; capturing: boolean; pending: number },
    outcome: DictationStatus["outcome"],
    /** Why the outcome is "failed", when a step failed. */
    failure: DictationFailure | null,
    /** A shortcut asked for the last capture. */
    byShortcut: boolean,
  ) => void;
  /** Whether an accepted job can still be cancelled by `cancelLast`. */
  onProcessing?: (cancellable: boolean) => void;
  onTranscript: (text: string) => void;
  /** A capture ended without a job: cancelled, or it failed to start. */
  onCaptureDropped?: (request: Request | undefined) => void;
  /** A job ended here because the core can no longer say how it ended. */
  onJobDropped?: (context: Context) => void;
  onError: (error: unknown) => void;
};

/** What this window keeps of a capture and the job it becomes. */
type Entry<Context, Request> = {
  request: Request | undefined;
  started: boolean;
  accepted: boolean;
  /** Of the capture, then of its job. */
  abort: AbortController;
  /** What `start` resolved, once the microphone is open. */
  opened: { context: Context } | null;
  recording: Recording | null;
  captured: Deferred;
  finished: Deferred;
};

type Deferred = { promise: Promise<void>; resolve: () => void };

function deferred(): Deferred {
  let resolve!: () => void;
  const promise = new Promise<void>((settle) => {
    resolve = settle;
  });
  return { promise, resolve };
}

/** Whole and never negative, as the core reads it. */
const elapsed = (since: number) =>
  Math.max(0, Math.round(performance.now() - since));

/**
 * Carries out what the dictation core (`crates/dictation-runtime`) decides.
 * The core owns which capture records, which jobs wait and in what order they
 * go in; this window tells it what was asked for and how each step went, and
 * does the steps: the microphone, the models and the text field, with the
 * settings and errors they need, which stay here.
 */
export class DictationController<Context, Request = never> {
  private entries = new Map<string, Entry<Context, Request>>();
  private errors = new Map<string, unknown>();
  private answers = new Map<string, (changed: boolean) => void>();
  private events: DictationEvent[] = [];
  private sending: Promise<void> | null = null;
  /** This window's number in the core; null until attached. */
  private executor: number | null = null;
  private insertionsPaused = false;
  /** Another window took over, for good. */
  private replaced = false;

  constructor(private readonly dependencies: Dependencies<Context, Request>) {}

  /** Takes dictation over from any earlier window, ahead of the first press. */
  attach() {
    return this.flush();
  }

  /**
   * Starts a capture; the shortcut's mode has already decided this press
   * starts one. A capture released while its microphone was still opening
   * goes on instead, as a quick double tap asks.
   */
  press(options: PressOptions<Request> = {}) {
    void this.send({ type: "press", press: this.enter(options) });
  }

  /** Does what the CLI or the wake word asks; whether it changed anything. */
  control(
    command: DictationControlCommand,
    options: PressOptions<Request> = {},
  ): Promise<boolean> {
    const press = this.enter(options);
    return new Promise((resolve) => {
      this.answers.set(press.id, resolve);
      void this.send({ type: "control", command, press });
    });
  }

  /** `mark` is given the request of the capture this ends, if one did. */
  release(mark?: (request: Request) => void) {
    if (mark) {
      const captures = [...this.entries.values()].filter(
        (entry) => !entry.accepted,
      );
      const capture = captures.find((entry) => entry.started) ?? captures.pop();
      if (capture?.request !== undefined) mark(capture.request);
    }
    void this.send({ type: "release" });
  }

  /** A double tap locked the capture, which now records hands-free. */
  lockHandsFree() {
    void this.send({ type: "handsFree" });
  }

  /** `capture` heard its stop phrase, or a long silence when null. */
  endHeard(capture: string, phrase: StopPhrase | null) {
    void this.send({ type: "endHeard", capture, phrase });
  }

  /** Tells the core which app `capture` dictates into. */
  target(capture: string, app: DictationTarget | null) {
    void this.send({ type: "targeted", capture, app });
  }

  /** Holds finished texts back until insertions resume. */
  pauseInsertions(paused: boolean) {
    this.insertionsPaused = paused;
    void this.send({ type: "insertionsPaused", paused });
  }

  /** Cancels the capture whose request `matches`, if it still records. */
  abandon(matches: (request: Request | undefined) => boolean) {
    for (const [capture, entry] of this.entries)
      if (matches(entry.request)) void this.send({ type: "abandon", capture });
  }

  /** Cancels the capture in progress; accepted jobs carry on. */
  async cancelCapture() {
    const captures = [...this.entries.values()].map(
      (entry) => entry.captured.promise,
    );
    void this.send({ type: "cancelCapture" });
    await Promise.all(captures);
  }

  /**
   * The cancel shortcut: cancels the capture in progress, or without one
   * the last accepted job whose text is not on its way in yet.
   */
  cancelLast() {
    void this.send({ type: "cancelLast" });
  }

  /** Cancels the capture in progress and every accepted job. */
  async cancel() {
    const jobs = [...this.entries.values()].map(
      (entry) => entry.finished.promise,
    );
    void this.send({ type: "cancelAll" });
    await Promise.all(jobs);
  }

  private enter({
    kind = "dictation",
    handsFree = false,
    byShortcut = false,
    request,
  }: PressOptions<Request>): Press {
    const id = crypto.randomUUID();
    this.entries.set(id, {
      request,
      started: false,
      accepted: false,
      abort: new AbortController(),
      opened: null,
      recording: null,
      captured: deferred(),
      finished: deferred(),
    });
    return {
      id,
      createdAt: new Date().toISOString(),
      kind,
      handsFree,
      byShortcut,
    };
  }

  private send(event: DictationEvent) {
    this.events.push(event);
    return this.flush();
  }

  // One call at a time, so events reach the core in the order they happened;
  // what happens during a call goes together in the next one.
  private flush() {
    this.sending ??= this.sendAll().finally(() => {
      this.sending = null;
      if (this.events.length > 0) void this.flush();
    });
    return this.sending;
  }

  private async sendAll() {
    if (this.replaced) return this.drop();
    try {
      if (this.executor === null) {
        const attached = await this.dependencies.attach();
        this.executor = attached.executor;
        await this.dependencies.onOrphans?.(attached);
        if (this.insertionsPaused)
          this.events.unshift({ type: "insertionsPaused", paused: true });
      }
      while (this.events.length > 0) {
        const events = this.events.splice(0);
        const result = await dictation.dispatchDictation(this.executor, events);
        if (result.status === "error") throw new Error(result.error);
        if (result.data === null) {
          this.replaced = true;
          return this.drop();
        }
        for (const effect of result.data) this.carryOut(effect);
        for (const event of events)
          if (event.type === "press" || event.type === "control")
            this.forgetUnlessStarted(event.press.id);
      }
    } catch (error) {
      // The core could not be reached: the next press attaches again.
      this.executor = null;
      this.drop();
      this.dependencies.onError(error);
    }
  }

  /** Ends everything here, since the core will not say how it ended. */
  private drop() {
    this.events = [];
    const entries = [...this.entries.values()];
    this.entries.clear();
    for (const entry of entries) {
      entry.abort.abort();
      this.dependencies.onCaptureDropped?.(entry.request);
      if (entry.opened) this.dependencies.onJobDropped?.(entry.opened.context);
      entry.captured.resolve();
      entry.finished.resolve();
    }
    for (const answer of this.answers.values()) answer(false);
    this.answers.clear();
    this.dependencies.onProcessing?.(false);
    if (entries.length > 0)
      this.dependencies.onStatus(
        { phase: "idle", capturing: false, pending: 0 },
        "cancelled",
        null,
        false,
      );
  }

  /** A press that joined the capture in progress starts none of its own. */
  private forgetUnlessStarted(id: string) {
    const entry = this.entries.get(id);
    if (!entry || entry.started) return;
    this.entries.delete(id);
    entry.captured.resolve();
    entry.finished.resolve();
  }

  private carryOut(effect: DictationEffect) {
    const { dependencies } = this;
    switch (effect.type) {
      case "status":
        return this.onStatus(effect.status);
      case "start": {
        const { press } = effect;
        const entry = this.entry(press.id);
        entry.started = true;
        dependencies.start(entry.abort.signal, press, entry.request).then(
          (context) => {
            entry.opened = { context };
            void this.send({ type: "started", capture: press.id });
          },
          (error: unknown) => {
            this.errors.set(press.id, error);
            void this.send({
              type: "startFailed",
              capture: press.id,
              message: messageOf(error),
            });
          },
        );
        return;
      }
      case "abortStart":
        return this.entry(effect.capture).abort.abort();
      case "cancelRecording":
        this.entry(effect.capture).abort.abort();
        void dependencies
          .cancel()
          .catch(dependencies.onError)
          .finally(() =>
            this.send({ type: "captureCancelled", capture: effect.capture }),
          );
        return;
      case "stop": {
        const { job, phrase } = effect;
        const entry = this.entry(job);
        entry.accepted = true;
        entry.abort = new AbortController();
        entry.captured.resolve();
        return this.step(job, async () => {
          const recording = await dependencies.stop(phrase);
          entry.recording = recording;
          return {
            type: "recorded",
            job,
            recording: {
              filePath: recording.filePath,
              durationMs: recording.durationMs,
              transcript: recording.transcript ?? null,
              silent: recording.speech === "none",
            },
          };
        });
      }
      case "captureDropped": {
        const entry = this.entry(effect.capture);
        this.entries.delete(effect.capture);
        dependencies.onCaptureDropped?.(entry.request);
        entry.captured.resolve();
        entry.finished.resolve();
        return;
      }
      case "tooManyPending":
        return dependencies.onError(
          new Error(
            t`Too many dictations are waiting to be transcribed. Try again when one finishes.`,
          ),
        );
      case "reportError":
        return dependencies.onError(this.errorOf(effect));
      case "processing":
        return dependencies.onProcessing?.(effect.cancellable);
      case "abortJob":
        return this.entry(effect.job).abort.abort();
      case "transcribe": {
        const { job } = effect;
        const { abort, recording } = this.entry(job);
        return this.step(job, async () => {
          const since = performance.now();
          const transcript = await dependencies.transcribe(
            recording ?? effect.recording,
            abort.signal,
            this.contextOf(job),
          );
          return { type: "transcribed", job, transcript, ms: elapsed(since) };
        });
      }
      case "refine": {
        const { job, text, raw } = effect;
        const { abort } = this.entry(job);
        return this.step(job, async () => {
          const context = this.contextOf(job);
          if (raw || !dependencies.refine)
            return {
              type: "refined",
              job,
              text:
                raw && dependencies.asHeard
                  ? await dependencies.asHeard(text, context)
                  : text,
              edit: false,
              ms: null,
            };
          const since = performance.now();
          const refined = await dependencies.refine(
            text,
            context,
            abort.signal,
          );
          return {
            type: "refined",
            job,
            text: refined.text,
            edit: refined.edit,
            ms: elapsed(since),
          };
        });
      }
      case "insert": {
        const { job, text, edit } = effect;
        return this.step(job, async () => {
          dependencies.onTranscript(text);
          const typed = await dependencies.insert(text, {
            context: this.contextOf(job),
            edit,
          });
          return { type: "inserted", job, text: typed || null };
        });
      }
      case "finish": {
        const { error, ...job } = effect.dictation;
        void dependencies
          .onJobFinished({
            ...job,
            context: this.contextOf(job.id),
            error:
              error === null
                ? null
                : error.type === "cancelled"
                  ? t`Dictation cancelled.`
                  : error.message,
          })
          .catch((caught: unknown) => {
            dependencies.onError(caught);
            return { claimedAudio: false };
          })
          .then(({ claimedAudio }) =>
            this.send({ type: "finished", job: job.id, claimedAudio }),
          );
        return;
      }
      case "discard":
        void dependencies
          .discard(effect.filePath)
          .catch(dependencies.onError)
          .finally(() => this.send({ type: "discarded", job: effect.job }));
        return;
      case "answer":
        this.answers.get(effect.press)?.(effect.changed);
        this.answers.delete(effect.press);
        return;
    }
  }

  private step(job: string, run: () => Promise<DictationEvent>) {
    run()
      .catch((error: unknown): DictationEvent => {
        this.errors.set(job, error);
        return {
          type: "stepFailed",
          job,
          failure:
            error instanceof NothingHeard
              ? { type: "nothingHeard" }
              : { type: "error", message: messageOf(error) },
        };
      })
      .then((event) => this.send(event))
      .catch(this.dependencies.onError);
  }

  private onStatus(status: DictationStatus) {
    const { failure } = status;
    this.dependencies.onStatus(
      {
        phase: status.phase,
        capturing: status.capture !== null,
        pending: status.jobs.length,
      },
      status.outcome,
      failure && { step: failure.step, error: this.errorOf(failure) },
      status.byShortcut,
    );
    for (const [id, entry] of this.entries) {
      if (!entry.accepted || status.jobs.includes(id)) continue;
      this.entries.delete(id);
      entry.finished.resolve();
    }
    for (const id of this.errors.keys())
      if (!this.entries.has(id) && id !== failure?.id) this.errors.delete(id);
  }

  private entry(id: string) {
    const entry = this.entries.get(id);
    if (!entry) throw new Error(`Unknown dictation ${id}`);
    return entry;
  }

  private contextOf(id: string) {
    const { opened } = this.entry(id);
    if (!opened) throw new Error(`Dictation ${id} never started`);
    return opened.context;
  }

  private errorOf({ id, message }: { id: string; message: string }) {
    return this.errors.get(id) ?? new Error(message);
  }
}

function messageOf(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}
