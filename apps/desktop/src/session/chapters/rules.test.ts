import { describe, expect, test } from "vitest";

import {
  closeChaptering,
  countFreshWords,
  mergePass,
  passDue,
  passPrompt,
  passWindow,
  recordPass,
  refinedStart,
  refineSections,
  startChaptering,
  type TranscriptLine,
} from "./rules";

const minute = 60_000;

function pass(title: string, sameTopic = false, summary = "") {
  return { title, summary, sameTopic };
}

function window(startMs: number, endMs = startMs + 3 * minute) {
  return { startMs, endMs };
}

function line(startMs: number, text: string, speaker = "You"): TranscriptLine {
  return { startMs, endMs: startMs + 5_000, speaker, text };
}

describe("live chapter passes", () => {
  test("a pass waits for three minutes and forty new words, and failures back off", () => {
    const state = startChaptering();
    const plan = { retryAtMs: 0, failures: 0 };
    expect(passDue(plan, state, 3 * minute - 1, 100)).toBe(false);
    expect(passDue(plan, state, 3 * minute, 39)).toBe(false);
    expect(passDue(plan, state, 3 * minute, 40)).toBe(true);

    const failed = recordPass(plan, false, 3 * minute);
    expect(passDue(failed, state, 3 * minute + 59_000, 100)).toBe(false);
    expect(passDue(failed, state, 4 * minute, 100)).toBe(true);
    const failedAgain = recordPass(failed, false, 4 * minute);
    expect(failedAgain.retryAtMs).toBe(6 * minute);
    expect(recordPass(failedAgain, true, 6 * minute)).toEqual({
      retryAtMs: 0,
      failures: 0,
    });
  });

  test("a Chinese or Japanese meeting reaches a pass on its characters, without spaces", () => {
    const lines = [line(0, "我们今天讨论第三季度的预算和招聘计划。".repeat(5))];
    expect(countFreshWords(lines, 0)).toBeGreaterThanOrEqual(40);
    expect(countFreshWords([line(0, "budget, numbers — and plans")], 0)).toBe(
      4,
    );
  });

  test("a meeting resumed with transcript but no chapters opens its first chapter where the new transcript starts", () => {
    const state = startChaptering([], 45 * minute);
    const { state: next } = mergePass(
      state,
      pass("Budget"),
      window(45 * minute + 5_000),
    );
    expect(next.chapters[0]!.startMs).toBe(45 * minute + 5_000);
  });

  test("a new topic opens a chapter only on the second pass in a row, dated at the first", () => {
    let state = startChaptering();
    let result = mergePass(state, pass("Budget for Q3"), window(0));
    expect(result.changed).toBe(true);
    state = result.state;
    expect(state.chapters).toEqual([
      { title: "Budget for Q3", summary: "", startMs: 0 },
    ]);

    result = mergePass(state, pass("Hiring plan"), window(3 * minute));
    expect(result.changed).toBe(false);
    result = mergePass(result.state, pass("Hiring roles"), window(6 * minute));
    expect(result.changed).toBe(true);
    expect(result.state.chapters.map((chapter) => chapter.startMs)).toEqual([
      0,
      3 * minute,
    ]);
    expect(result.state.coveredMs).toBe(9 * minute);
  });

  test("a single pass away returns to the topic without opening a chapter", () => {
    let state = mergePass(startChaptering(), pass("Budget"), window(0)).state;
    state = mergePass(state, pass("Office lunch"), window(3 * minute)).state;
    state = mergePass(
      state,
      pass("Budget numbers", true),
      window(6 * minute),
    ).state;
    state = mergePass(state, pass("Hiring plan"), window(9 * minute)).state;
    expect(state.chapters).toHaveLength(1);
  });

  test("a name sharing the chapter's words stays, but the model's flag alone does not", () => {
    let state = mergePass(
      startChaptering(),
      pass("Database migration"),
      window(0),
    ).state;
    state = mergePass(
      state,
      pass("Database migration rollout"),
      window(3 * minute),
    ).state;
    state = mergePass(
      state,
      pass("Database migration risks"),
      window(6 * minute),
    ).state;
    expect(state.chapters).toHaveLength(1);
    expect(state.pending).toBeNull();

    state = mergePass(
      state,
      pass("Holiday plans", true),
      window(9 * minute),
    ).state;
    expect(state.pending?.title).toBe("Holiday plans");
  });

  test("a chapter lasts at least ninety seconds", () => {
    let state = mergePass(startChaptering(), pass("Budget"), window(0)).state;
    state = mergePass(state, pass("Hiring"), window(60_000)).state;
    const result = mergePass(state, pass("Hiring"), window(4 * minute));
    expect(result.state.chapters).toHaveLength(1);
    expect(result.state.pending?.startMs).toBe(4 * minute);
  });

  test("stopping opens a departure still waiting for its second pass", () => {
    let state = mergePass(startChaptering(), pass("Budget"), window(0)).state;
    state = mergePass(state, pass("Hiring"), window(3 * minute)).state;
    const closed = closeChaptering(state);
    expect(closed.changed).toBe(true);
    expect(closed.state.chapters.map((chapter) => chapter.title)).toEqual([
      "Budget",
      "Hiring",
    ]);
  });

  test("the prompt reads only the newest lines that fit, then names the current chapter", () => {
    const lines = [
      line(0, "old ".repeat(30)),
      line(10_000, "covered but long ".repeat(10)),
      line(20_000, "newest words here"),
    ];
    const read = passWindow(lines, 6_000, 60);
    expect(read).toMatchObject({ skipped: true, startMs: 10_000 });
    expect(passPrompt(read!, "Budget", ["Acme"])).toBe(
      "Names and terms that may appear: Acme\n\nNew transcript:\n[…]\n[00:20] You: newest words here\n\nCurrent chapter: Budget",
    );
  });
});

describe("boundary pass", () => {
  const chapters = [
    { title: "Budget", summary: "", startMs: 0 },
    { title: "Hiring", summary: "", startMs: 4 * minute },
  ];
  const lines = [
    line(3 * minute, "budget wrap up"),
    line(3 * minute + 30_000, "now about hiring"),
    line(3 * minute + 50_000, "two roles"),
    line(4 * minute, "interviews"),
    line(4 * minute + 30_000, "offers"),
  ];

  test("moves the boundary to the line where the model says the next topic begins", () => {
    const [section] = refineSections(lines, chapters);
    expect(refinedStart(section!, [2, 3, 4, 5], 4 * minute, 0)).toBe(
      3 * minute + 30_000,
    );
  });

  test("keeps the live boundary when the answer does not support the chapter after", () => {
    const [section] = refineSections(lines, chapters);
    expect(refinedStart(section!, [1], 4 * minute, 0)).toBeNull();
    expect(refinedStart(section!, [], 4 * minute, 0)).toBeNull();
  });
});
