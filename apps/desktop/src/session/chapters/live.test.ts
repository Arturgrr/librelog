import type { generateText, LanguageModel } from "ai";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { LiveChaptersService } from "./live";
import { REFINE_INSTRUCTIONS, type TranscriptLine } from "./rules";
import type { StoredChapters } from "./storage";

import type { GeneralState } from "~/store/zustand/listener/general-shared";

type Live = GeneralState["live"];

const minute = 60_000;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(console, "info").mockImplementation(() => {});
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function speech(fromMs: number, toMs: number, text: string): TranscriptLine[] {
  const lines: TranscriptLine[] = [];
  for (let startMs = fromMs; startMs < toMs; startMs += 30_000) {
    lines.push({
      startMs,
      endMs: startMs + 30_000,
      speaker: "You",
      text: `${text} `.repeat(10).trim(),
    });
  }
  return lines;
}

test("a pass still running at Stop is discarded, and the departure it was confirming opens", async () => {
  let live = {
    status: "active",
    sessionId: "s1",
    finalizingBySession: {},
    postStopProcessingBySession: {},
    batchTranscriptionPendingBySession: {},
  } as unknown as Live;
  let notify: (live: Live) => void = () => {};
  let turns: TranscriptLine[] = [];
  let stored: StoredChapters = { refined: false, chapters: [] };
  const saves: StoredChapters[] = [];
  const answers: Array<(title: string) => void> = [];

  const generate = vi.fn((options: { system?: string }) => {
    if (options.system === REFINE_INSTRUCTIONS) {
      return Promise.resolve({ output: { lines: [] } });
    }
    return new Promise((resolve) =>
      answers.push((title) =>
        resolve({ output: { title, summary: "", same_topic: false } }),
      ),
    );
  }) as unknown as typeof generateText;

  const service = new LiveChaptersService({
    subscribe: (listener) => {
      notify = listener;
      return () => {};
    },
    getLive: () => live,
    isEnabled: () => true,
    getModel: () => ({}) as LanguageModel,
    getTerms: () => [],
    loadTranscript: async () => ({ turns, sentences: turns }),
    load: async () => stored,
    save: async (_, next) => {
      stored = next;
      saves.push(next);
    },
    generate,
  });
  service.start();

  turns = speech(0, 4 * minute, "budget numbers");
  await vi.advanceTimersByTimeAsync(15_000);
  answers.shift()!("Budget");
  turns = [...turns, ...speech(4 * minute, 8 * minute, "hiring roles")];
  await vi.advanceTimersByTimeAsync(4 * minute);
  answers.shift()!("Hiring");
  turns = [...turns, ...speech(8 * minute, 12 * minute, "travel policy")];
  await vi.advanceTimersByTimeAsync(4 * minute);
  expect(answers).toHaveLength(1);

  live = { ...live, status: "inactive", sessionId: null };
  notify(live);
  answers.shift()!("Travel");
  await vi.advanceTimersByTimeAsync(minute);

  expect(stored.chapters.map((chapter) => chapter.title)).toEqual([
    "Budget",
    "Hiring",
  ]);
  expect(stored.chapters[1]!.startMs).toBe(4 * minute);
  expect(stored.refined).toBe(true);
  expect(saves.some((save) => save.chapters.length > 2)).toBe(false);
  service.dispose();
});
