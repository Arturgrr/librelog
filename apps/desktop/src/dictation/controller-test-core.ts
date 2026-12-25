import type {
  DictationAttached,
  DictationEffect,
  DictationEvent,
  DictationOutcome,
  DictationRecording,
  DictationStatus,
  DictationStep,
  DictationTranscript,
  Press,
  StepFailure,
  StopPhrase,
} from "@anlg/plugin-dictation";

type Capture = {
  press: Press;
  opened: boolean;
  released: boolean;
  cancelled: boolean;
  phrase: StopPhrase | null;
};

type Job = {
  press: Press;
  cancelled: boolean;
  keepAudio: boolean;
  stage:
    | "recording"
    | "queued"
    | "transcribing"
    | "refining"
    | "holding"
    | "inserting"
    | "finishing"
    | "discarding";
  stopFailure: StepFailure | null;
  recording: DictationRecording | null;
  transcript: DictationTranscript | null;
  holding: { text: string; edit: boolean };
  finalText: string | null;
  transcribeMs: number | null;
  refineMs: number | null;
};

const QUIET: StepFailure = { type: "nothingHeard" };

/**
 * A stand-in for the Rust core in tests that run without it. It is only as
 * good as its agreement with `crates/dictation-runtime`, which
 * `controller.test.ts` checks against the vectors that crate's tests write.
 */
export class TestDictationCore {
  private capture: Capture | null = null;
  private jobs: Job[] = [];
  private paused = false;
  private byShortcut = false;
  private outcome: DictationOutcome = "failed";
  private failure: DictationStatus["failure"] = null;
  private effects: DictationEffect[] = [];

  /** The commands of `@anlg/plugin-dictation` a controller drives it with. */
  static commands() {
    let core = new TestDictationCore();
    let executor = 0;
    return {
      attachDictation: async () => {
        core = new TestDictationCore();
        const data: DictationAttached = {
          executor: ++executor,
          orphans: [],
          recordingOwner: null,
        };
        return { status: "ok" as const, data };
      },
      dispatchDictation: async (from: number, events: DictationEvent[]) => ({
        status: "ok" as const,
        data:
          from === executor
            ? events.flatMap((event) => core.reduce(event))
            : null,
      }),
    };
  }

  reduce(event: DictationEvent): DictationEffect[] {
    this.effects = [];
    const processing = this.cancellable() !== undefined;
    this.handle(event);
    const cancellable = this.cancellable() !== undefined;
    if (cancellable !== processing)
      this.effects.push({ type: "processing", cancellable });
    return this.effects;
  }

  private status(): DictationStatus {
    return {
      phase: this.capture
        ? this.capture.opened
          ? "recording"
          : "starting"
        : this.jobs.length > 0
          ? "transcribing"
          : "idle",
      capture: this.capture?.press.id ?? null,
      byShortcut: this.byShortcut,
      jobs: this.jobs.map((job) => job.press.id),
      outcome: this.outcome,
      failure: this.outcome === "failed" ? this.failure : null,
    };
  }

  private cancellable() {
    const left = this.jobs.filter(
      (job) =>
        !job.cancelled &&
        !["inserting", "finishing", "discarding"].includes(job.stage),
    );
    return left[left.length - 1];
  }

  private emit() {
    this.effects.push({ type: "status", status: this.status() });
  }

  private jobAt(id: string, stage: Job["stage"]) {
    return this.jobs.find((job) => job.press.id === id && job.stage === stage);
  }

  private handle(event: DictationEvent) {
    const { capture } = this;
    switch (event.type) {
      case "press":
        return this.press(event.press);
      case "control":
        this.effects.push({
          type: "answer",
          press: event.press.id,
          changed: this.control(event.command, event.press),
        });
        return;
      case "release":
        return this.release();
      case "handsFree":
        if (!capture) return;
        capture.press = { ...capture.press, handsFree: true };
        return this.advance();
      case "endHeard":
        if (capture?.press.id !== event.capture) return;
        if (!capture.press.handsFree || capture.cancelled) return;
        capture.phrase = event.phrase ?? capture.phrase;
        return this.release();
      case "cancelCapture":
        return this.cancelCapture();
      case "cancelLast": {
        if (capture && !capture.cancelled) return this.cancelCapture();
        const job = this.cancellable();
        if (!job) return;
        job.cancelled = true;
        job.keepAudio = true;
        this.effects.push({ type: "abortJob", job: job.press.id });
        return this.advance();
      }
      case "abandon":
        if (capture?.press.id === event.capture) this.cancelCapture();
        return;
      case "cancelAll":
        for (const job of this.jobs) {
          if (job.cancelled) continue;
          job.cancelled = true;
          this.effects.push({ type: "abortJob", job: job.press.id });
        }
        this.cancelCapture();
        return this.advance();
      case "insertionsPaused":
        this.paused = event.paused;
        return this.advance();
      case "targeted":
        return;
      case "started":
        if (capture?.press.id !== event.capture || capture.opened) return;
        if (capture.cancelled) {
          this.effects.push({
            type: "cancelRecording",
            capture: event.capture,
          });
          return;
        }
        capture.opened = true;
        this.emit();
        if (capture.released) this.accept(capture);
        else this.advance();
        return;
      case "startFailed":
        if (capture?.press.id !== event.capture || capture.opened) return;
        if (!capture.cancelled) {
          const { capture: id, message } = event;
          this.outcome = "failed";
          this.failure = { step: "start", id, message };
          this.effects.push({ type: "reportError", id, message });
        }
        return this.dropCapture(capture);
      case "captureCancelled":
        if (capture?.press.id === event.capture && capture.cancelled)
          this.dropCapture(capture);
        return;
      case "recorded": {
        const job = this.jobAt(event.job, "recording");
        if (!job) return;
        job.recording = event.recording;
        job.stage = "queued";
        return this.advance();
      }
      case "transcribed": {
        const job = this.jobAt(event.job, "transcribing");
        if (!job) return;
        job.transcript = {
          ...event.transcript,
          text: event.transcript.text.trim(),
        };
        job.transcribeMs = event.ms;
        return this.heard(job);
      }
      case "refined": {
        const job = this.jobAt(event.job, "refining");
        if (!job) return;
        const raw = job.press.kind === "raw";
        const text = raw ? event.text.trim() : event.text;
        if (raw && !text) return this.end(job, QUIET, "refine");
        job.finalText = text;
        job.refineMs = event.ms;
        job.stage = "holding";
        job.holding = { text, edit: event.edit };
        if (job.cancelled) return this.end(job, QUIET, "refine");
        return this.advance();
      }
      case "inserted": {
        const job = this.jobAt(event.job, "inserting");
        if (!job) return;
        job.finalText = event.text || job.finalText;
        return this.end(job, null, "insert");
      }
      case "stepFailed": {
        const job = this.jobs.find((job) => job.press.id === event.job);
        switch (job?.stage) {
          case "recording":
            job.stopFailure = event.failure;
            job.stage = "queued";
            return this.advance();
          case "transcribing":
            return this.end(job, event.failure, "transcribe");
          case "refining":
            return this.end(job, event.failure, "refine");
          case "inserting":
            return this.end(job, event.failure, "insert");
        }
        return;
      }
      case "finished": {
        const job = this.jobAt(event.job, "finishing");
        if (!job) return;
        if (!job.recording || event.claimedAudio) return this.removeFirst();
        job.stage = "discarding";
        this.effects.push({
          type: "discard",
          job: event.job,
          filePath: job.recording.filePath,
        });
        return;
      }
      case "discarded":
        if (this.jobAt(event.job, "discarding")) this.removeFirst();
        return;
    }
  }

  private press(press: Press) {
    if (this.capture) {
      if (!this.capture.opened) this.capture.released = false;
      return;
    }
    if (this.jobs.length >= 5) {
      this.effects.push(
        { type: "tooManyPending" },
        { type: "captureDropped", capture: press.id },
      );
      return;
    }
    this.byShortcut = press.byShortcut;
    this.capture = {
      press,
      opened: false,
      released: false,
      cancelled: false,
      phrase: null,
    };
    this.emit();
    this.effects.push({ type: "start", press });
  }

  private control(
    command: "start" | "stop" | "toggle" | "cancel",
    press: Press,
  ) {
    if (!this.capture) {
      if (command !== "start" && command !== "toggle") return false;
      this.press(press);
      return true;
    }
    if (command === "start") return false;
    if (command === "cancel") this.cancelCapture();
    else this.release();
    return true;
  }

  private release() {
    const { capture } = this;
    if (!capture || capture.cancelled) return;
    if (capture.opened) this.accept(capture);
    else capture.released = true;
  }

  private accept({ press, phrase }: Capture) {
    this.capture = null;
    this.effects.push({ type: "stop", job: press.id, phrase });
    this.jobs.push({
      press,
      cancelled: false,
      keepAudio: false,
      stage: "recording",
      stopFailure: null,
      recording: null,
      transcript: null,
      holding: { text: "", edit: false },
      finalText: null,
      transcribeMs: null,
      refineMs: null,
    });
    this.emit();
    this.advance();
  }

  private cancelCapture() {
    const { capture } = this;
    if (!capture || capture.cancelled) return;
    capture.cancelled = true;
    this.outcome = "cancelled";
    this.effects.push({
      type: capture.opened ? "cancelRecording" : "abortStart",
      capture: capture.press.id,
    });
  }

  private dropCapture(capture: Capture) {
    this.capture = null;
    this.effects.push({ type: "captureDropped", capture: capture.press.id });
    this.emit();
    this.advance();
  }

  private advance() {
    const job = this.jobs[0];
    if (job?.stage === "queued") {
      if (job.stopFailure) return this.end(job, job.stopFailure, "transcribe");
      if (job.cancelled || !job.recording)
        return this.end(job, QUIET, "transcribe");
      const { recording } = job;
      if (recording.silent) return this.heard(job);
      if (recording.transcript) {
        const { transcript } = recording;
        job.transcript = { ...transcript, text: transcript.text.trim() };
        return this.heard(job);
      }
      job.stage = "transcribing";
      this.effects.push({ type: "transcribe", job: job.press.id, recording });
    } else if (job?.stage === "holding" && !this.holds(job)) {
      if (job.cancelled) return this.end(job, QUIET, "refine");
      if (this.paused) return;
      job.stage = "inserting";
      this.effects.push({ type: "insert", job: job.press.id, ...job.holding });
    }
  }

  private holds(job: Job) {
    const { capture } = this;
    if (!capture) return false;
    return !capture.opened || !capture.press.handsFree || job.holding.edit;
  }

  private heard(job: Job) {
    if (!job.transcript?.text || job.cancelled)
      return this.end(job, QUIET, "transcribe");
    job.stage = "refining";
    this.effects.push({
      type: "refine",
      job: job.press.id,
      text: job.transcript.text,
      raw: job.press.kind === "raw",
    });
  }

  private end(job: Job, failure: StepFailure | null, step: DictationStep) {
    const { id } = job.press;
    const inserted = failure === null;
    const message =
      failure?.type === "error" && !job.cancelled ? failure.message : null;
    this.failure = message === null ? null : { step, id, message };
    if (message !== null)
      this.effects.push({ type: "reportError", id, message });
    this.outcome = inserted
      ? "completed"
      : message === null
        ? "cancelled"
        : "failed";
    job.stage = "finishing";
    const rawText = job.transcript?.text ?? "";
    this.effects.push({
      type: "finish",
      dictation: {
        id,
        createdAt: job.press.createdAt,
        durationMs: job.recording?.durationMs ?? 0,
        provider: job.transcript?.provider ?? null,
        model: job.transcript?.model ?? null,
        language: job.transcript?.language ?? null,
        rawText,
        finalText: job.finalText ?? rawText,
        inserted,
        cancelled: job.cancelled,
        keepAudio: job.keepAudio,
        audioPath: job.recording?.filePath ?? null,
        error: inserted
          ? null
          : job.cancelled
            ? { type: "cancelled" }
            : message === null
              ? null
              : { type: "failed", message },
        raw: job.press.kind === "raw",
        transcribeMs: job.transcribeMs,
        refineMs: job.refineMs,
      },
    });
  }

  private removeFirst() {
    this.jobs.shift();
    this.emit();
    this.advance();
  }
}
