import { generateText, type LanguageModel, Output } from "ai";
import { z } from "zod";

import {
  type Chapter,
  type Chaptering,
  closeChaptering,
  countFreshWords,
  type GeneratedChapter,
  mergePass,
  PASS_INSTRUCTIONS,
  PASS_INTERVAL_MS,
  passDue,
  type PassPlan,
  passPrompt,
  passWindow,
  recordPass,
  REFINE_INSTRUCTIONS,
  refinedStart,
  refinePrompt,
  refineSections,
  startChaptering,
  type TranscriptLine,
} from "./rules";
import type { StoredChapters } from "./storage";

import type { GeneralState } from "~/store/zustand/listener/general-shared";

const CHECK_INTERVAL_MS = 15_000;
const IDLE_CHECK_INTERVAL_MS = 30_000;
const PASS_TIMEOUT_MS = 30_000;
const REFINE_TIMEOUT_MS = 60_000;
const REFINE_CALL_TIMEOUT_MS = 20_000;
const MAX_OUTPUT_TOKENS = 256;
// A model that keeps failing is left alone for the rest of the recording.
const MAX_PASS_FAILURES = 5;

const passSchema = z.object({
  title: z.string(),
  summary: z.string(),
  same_topic: z.boolean(),
});
const refineSchema = z.object({ lines: z.array(z.number()) });

type Live = GeneralState["live"];

export type LiveChaptersDeps = {
  subscribe: (listener: (live: Live) => void) => () => void;
  getLive: () => Live;
  // Read when a recording starts, like Hex's Labs toggle.
  isEnabled: () => boolean;
  // Null while no language model is configured or AI is turned off.
  // `live` while the meeting is still being recorded.
  getModel: (
    sessionId: string,
    live: boolean,
  ) => LanguageModel | null | Promise<LanguageModel | null>;
  getTerms: () => string[];
  // Turns for the live passes and sentences for the boundary pass, both on
  // the session's transcript timeline.
  loadTranscript: (
    sessionId: string,
  ) => Promise<{ turns: TranscriptLine[]; sentences: TranscriptLine[] }>;
  load: (sessionId: string) => Promise<StoredChapters>;
  save: (sessionId: string, stored: StoredChapters) => Promise<void>;
  generate?: typeof generateText;
};

type Run = {
  sessionId: string;
  state: Chaptering;
  plan: PassPlan;
  stopped: boolean;
  abort: AbortController;
  timer: ReturnType<typeof setTimeout> | null;
  ready: Promise<void>;
};

/**
 * Chapters the meeting that is recording, one model call at a time, and
 * after it stops and its transcript settles, runs the boundary pass once.
 * Failures are logged and back off, and stop the passes for the recording
 * after a few in a row; nothing is shown to the user.
 */
export class LiveChaptersService {
  private run: Run | null = null;
  private recording: string | null = null;
  // A stopped run still saving its chapters, by session: a resumed meeting
  // reads them once they are saved.
  private stopping = new Map<string, Promise<void>>();
  private refining = new Map<string, AbortController>();
  private awaitingRefine = new Set<string>();
  private unsubscribe: (() => void) | null = null;

  constructor(private deps: LiveChaptersDeps) {}

  start() {
    this.unsubscribe = this.deps.subscribe((live) => this.onLive(live));
    this.onLive(this.deps.getLive());
  }

  dispose() {
    this.unsubscribe?.();
    this.unsubscribe = null;
    if (this.run) this.halt(this.run);
    this.run = null;
    for (const abort of this.refining.values()) abort.abort();
    this.refining.clear();
    this.awaitingRefine.clear();
  }

  private onLive(live: Live) {
    const recording =
      live.status === "active" && live.sessionId ? live.sessionId : null;
    if (recording !== this.recording) {
      this.recording = recording;
      if (this.run) {
        const { sessionId } = this.run;
        const stopped = this.stop(this.run).finally(() => {
          if (this.stopping.get(sessionId) === stopped) {
            this.stopping.delete(sessionId);
          }
        });
        this.stopping.set(sessionId, stopped);
      }
      this.run = null;
      if (recording) {
        this.awaitingRefine.delete(recording);
        this.refining.get(recording)?.abort();
        if (this.deps.isEnabled()) this.run = this.begin(recording);
      }
    }
    for (const sessionId of this.awaitingRefine) {
      if (settled(live, sessionId)) {
        this.awaitingRefine.delete(sessionId);
        void this.refine(sessionId);
      }
    }
  }

  private begin(sessionId: string): Run {
    const run: Run = {
      sessionId,
      state: startChaptering(),
      plan: { retryAtMs: 0, failures: 0 },
      stopped: false,
      abort: new AbortController(),
      timer: null,
      ready: Promise.resolve(),
    };
    const stopping = this.stopping.get(sessionId);
    run.ready = (async () => {
      if (stopping) {
        await stopping;
        if (run.stopped) return;
      }
      try {
        // A resumed meeting keeps its chapters and reads only what follows.
        const [stored, transcript] = await Promise.all([
          this.deps.load(sessionId),
          this.deps.loadTranscript(sessionId),
        ]);
        run.state = startChaptering(
          stored.chapters,
          timelineEnd(transcript.turns),
        );
      } catch (error) {
        console.warn("[chapters] could not read the meeting", error);
      }
      this.schedule(run, CHECK_INTERVAL_MS);
    })();
    return run;
  }

  private schedule(run: Run, delayMs: number) {
    if (run.stopped) return;
    run.timer = setTimeout(() => void this.tick(run), delayMs);
  }

  private async tick(run: Run) {
    run.timer = null;
    if (run.stopped) return;
    const model = await this.deps.getModel(run.sessionId, true);
    if (run.stopped) return;
    if (!model) {
      this.schedule(run, IDLE_CHECK_INTERVAL_MS);
      return;
    }

    let turns: TranscriptLine[];
    try {
      ({ turns } = await this.deps.loadTranscript(run.sessionId));
    } catch (error) {
      console.debug("[chapters] could not read the transcript", error);
      this.schedule(run, IDLE_CHECK_INTERVAL_MS);
      return;
    }
    if (run.stopped) return;

    const timelineMs = timelineEnd(turns);
    const fresh = countFreshWords(turns, run.state.coveredMs);
    const window = passDue(run.plan, run.state, timelineMs, fresh)
      ? passWindow(turns, run.state.coveredMs)
      : null;
    if (!window) {
      // Meeting time advances with the clock, so wait until a pass could be due.
      const untilDue = run.state.coveredMs + PASS_INTERVAL_MS - timelineMs;
      this.schedule(
        run,
        untilDue > 0
          ? Math.max(CHECK_INTERVAL_MS, untilDue)
          : IDLE_CHECK_INTERVAL_MS,
      );
      return;
    }

    const started = Date.now();
    try {
      const generated = await this.askPass(
        model,
        passPrompt(
          window,
          run.state.chapters[run.state.chapters.length - 1]?.title,
          this.deps.getTerms(),
        ),
        run.abort.signal,
      );
      // Stop already took the chapters; a late pass is discarded.
      if (run.stopped) return;
      const { state, changed } = mergePass(run.state, generated, window);
      run.state = state;
      run.plan = recordPass(run.plan, true, timelineMs);
      console.info("[chapters] live pass", {
        elapsedMs: Date.now() - started,
        changed,
        chapters: state.chapters.length,
      });
      if (changed) await this.persist(run.sessionId, state.chapters, false);
    } catch (error) {
      if (run.stopped) return;
      run.plan = recordPass(run.plan, false, timelineMs);
      console.warn("[chapters] live pass failed", {
        elapsedMs: Date.now() - started,
        error,
      });
      if (run.plan.failures >= MAX_PASS_FAILURES) {
        console.warn("[chapters] live passes stopped after repeated failures");
        return;
      }
    }
    this.schedule(run, CHECK_INTERVAL_MS);
  }

  private halt(run: Run) {
    run.stopped = true;
    run.abort.abort();
    if (run.timer) clearTimeout(run.timer);
    run.timer = null;
  }

  private async stop(run: Run) {
    this.halt(run);
    await run.ready;
    const { state, changed } = closeChaptering(run.state);
    if (changed) await this.persist(run.sessionId, state.chapters, false);
    // Resumed meanwhile: its own stop asks for the boundary pass.
    if (this.recording === run.sessionId) return;
    this.awaitingRefine.add(run.sessionId);
    this.onLive(this.deps.getLive());
  }

  private async refine(sessionId: string) {
    const model = await this.deps.getModel(sessionId, false);
    if (!model) return;
    const abort = new AbortController();
    this.refining.set(sessionId, abort);
    const started = Date.now();
    try {
      const stored = await this.deps.load(sessionId);
      if (stored.refined || stored.chapters.length < 2) return;
      const { sentences } = await this.deps.loadTranscript(sessionId);
      const chapters = stored.chapters.map((chapter) => ({ ...chapter }));
      const deadline = started + REFINE_TIMEOUT_MS;
      let answered = 0;
      let moved = 0;
      for (const section of refineSections(sentences, stored.chapters)) {
        const remaining = deadline - Date.now();
        if (abort.signal.aborted || remaining <= 0) break;
        try {
          const aboutNext = await this.askRefine(
            model,
            refinePrompt(section, stored.chapters, this.deps.getTerms()),
            Math.min(remaining, REFINE_CALL_TIMEOUT_MS),
            abort.signal,
          );
          answered += 1;
          const start = refinedStart(
            section,
            aboutNext,
            stored.chapters[section.chapter]!.startMs,
            chapters[section.chapter - 1]!.startMs,
          );
          if (start !== null) {
            chapters[section.chapter]!.startMs = start;
            moved += 1;
          }
        } catch (error) {
          if (abort.signal.aborted) return;
          console.warn("[chapters] boundary call failed", error);
        }
      }
      if (abort.signal.aborted || answered === 0) return;
      // A recording resumed meanwhile, or the chapters changed: keep them.
      const current = await this.deps.load(sessionId);
      if (
        abort.signal.aborted ||
        !sameChapters(current.chapters, stored.chapters)
      ) {
        return;
      }
      await this.persist(sessionId, chapters, true);
      console.info("[chapters] refined boundaries", {
        elapsedMs: Date.now() - started,
        moved,
      });
    } catch (error) {
      console.warn("[chapters] could not refine chapters", error);
    } finally {
      if (this.refining.get(sessionId) === abort) {
        this.refining.delete(sessionId);
      }
    }
  }

  private async askPass(
    model: LanguageModel,
    prompt: string,
    signal: AbortSignal,
  ): Promise<GeneratedChapter> {
    const result = await (this.deps.generate ?? generateText)({
      model,
      system: PASS_INSTRUCTIONS,
      prompt,
      output: Output.object({ schema: passSchema }),
      maxRetries: 0,
      maxOutputTokens: MAX_OUTPUT_TOKENS,
      timeout: { totalMs: PASS_TIMEOUT_MS },
      abortSignal: signal,
    });
    const output = result.output as z.infer<typeof passSchema>;
    return {
      title: output.title,
      summary: output.summary,
      sameTopic: output.same_topic,
    };
  }

  private async askRefine(
    model: LanguageModel,
    prompt: string,
    timeoutMs: number,
    signal: AbortSignal,
  ): Promise<number[]> {
    const result = await (this.deps.generate ?? generateText)({
      model,
      system: REFINE_INSTRUCTIONS,
      prompt,
      output: Output.object({ schema: refineSchema }),
      maxRetries: 0,
      maxOutputTokens: MAX_OUTPUT_TOKENS,
      timeout: { totalMs: timeoutMs },
      abortSignal: signal,
    });
    return (result.output as z.infer<typeof refineSchema>).lines;
  }

  private async persist(
    sessionId: string,
    chapters: Chapter[],
    refined: boolean,
  ) {
    try {
      await this.deps.save(sessionId, { refined, chapters });
    } catch (error) {
      console.warn("[chapters] could not save chapters", error);
    }
  }
}

// Stopped and done finalizing, so the transcript the boundary pass reads is
// the one the meeting keeps.
function settled(live: Live, sessionId: string) {
  if (live.sessionId === sessionId && live.status !== "inactive") return false;
  return !(
    live.finalizingBySession[sessionId] ||
    live.postStopProcessingBySession[sessionId] ||
    live.batchTranscriptionPendingBySession[sessionId]
  );
}

function timelineEnd(lines: TranscriptLine[]) {
  return lines.reduce((end, line) => Math.max(end, line.endMs), 0);
}

function sameChapters(left: Chapter[], right: Chapter[]) {
  return (
    left.length === right.length &&
    left.every(
      (chapter, index) =>
        chapter.title === right[index]!.title &&
        chapter.startMs === right[index]!.startMs,
    )
  );
}
