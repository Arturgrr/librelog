import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  commands,
  type DictationEffect,
  type DictationEvent,
} from "@anlg/plugin-dictation";

import { DictationController } from "./controller";
import { TestDictationCore } from "./controller-test-core";

vi.mock("@anlg/plugin-dictation", async () => ({
  commands: (
    await import("./controller-test-core")
  ).TestDictationCore.commands(),
}));

const attach = async () => {
  const attached = await commands.attachDictation("test");
  if (attached.status === "error") throw new Error(attached.error);
  return attached.data;
};

const said = (text: string) => ({
  text,
  provider: "deepgram",
  model: "nova-3",
  language: "ko,en",
});

function setup() {
  let recordings = 0;
  const dependencies = {
    attach,
    start: vi.fn().mockResolvedValue("capture"),
    stop: vi.fn(async () => ({
      filePath: `/tmp/dictation-${++recordings}.wav`,
      durationMs: 1_000,
      transcript: null,
      speech: "detected" as "none" | "detected" | "unconfirmed",
    })),
    cancel: vi.fn().mockResolvedValue(undefined),
    transcribe: vi.fn().mockResolvedValue(said("안녕하세요, world.")),
    insert: vi.fn().mockResolvedValue(undefined),
    discard: vi.fn().mockResolvedValue(undefined),
    onJobFinished: vi.fn().mockResolvedValue({ claimedAudio: false }),
    onStatus: vi.fn(),
    onTranscript: vi.fn(),
    onError: vi.fn(),
  };
  return { ...dependencies, controller: new DictationController(dependencies) };
}

function gate<T>() {
  let open!: (value: T) => void;
  const promise = new Promise<T>((resolve) => {
    open = resolve;
  });
  return { promise, open };
}

const status = (state: ReturnType<typeof setup>) =>
  state.onStatus.mock.lastCall?.[0];

const settle = async (state: ReturnType<typeof setup>, phase = "idle") => {
  await vi.waitFor(() => expect(status(state)?.phase).toBe(phase));
};

/** Records one dictation and leaves it to the queue. */
const dictate = async (state: ReturnType<typeof setup>) => {
  state.controller.press();
  await vi.waitFor(() => expect(status(state)?.phase).toBe("recording"));
  state.controller.release();
};

describe("system dictation", () => {
  afterEach(() => vi.useRealTimers());

  it("finishes a shortcut released while the microphone is still starting", async () => {
    const state = setup();
    state.controller.press();
    state.controller.release();
    await settle(state);
    expect(state.insert.mock.calls.map(([text]) => text)).toEqual([
      "안녕하세요, world.",
    ]);
    expect(state.discard).toHaveBeenCalledWith("/tmp/dictation-1.wav");
  });

  // A double tap's second press, landing while the first tap's microphone
  // opened, was dropped, and the dictation it was to lock ended at once.
  it("keeps recording when pressed again before the microphone opened", async () => {
    const state = setup();
    const opened = gate<string>();
    state.start.mockReturnValueOnce(opened.promise);
    state.controller.press();
    state.controller.release();
    state.controller.press();
    opened.open("capture");
    await settle(state, "recording");
    expect(state.stop).not.toHaveBeenCalled();
    state.controller.release();
    await settle(state);
    expect(state.insert).toHaveBeenCalledOnce();
  });

  it("types a dictation without processing exactly as heard, and says so to history", async () => {
    const state = setup();
    const refine = vi.fn();
    const controller = new DictationController({ ...state, refine });
    controller.press({ kind: "raw" });
    await settle(state, "recording");
    controller.release();
    await settle(state);
    expect(refine).not.toHaveBeenCalled();
    expect(state.insert.mock.calls.map(([text]) => text)).toEqual([
      "안녕하세요, world.",
    ]);
    expect(state.onJobFinished.mock.lastCall?.[0]).toMatchObject({
      raw: true,
      finalText: "안녕하세요, world.",
    });
  });

  it("cancels a pending microphone start without transcribing", async () => {
    const state = setup();
    state.controller.press();
    await state.controller.cancelCapture();
    expect(state.cancel).toHaveBeenCalledOnce();
    expect(state.transcribe).not.toHaveBeenCalled();
    expect(state.insert).not.toHaveBeenCalled();
    expect(status(state)?.phase).toBe("idle");
  });

  it("never cancels another recorder when its start was rejected", async () => {
    const state = setup();
    state.start.mockRejectedValueOnce(new Error("Already recording"));
    state.controller.press();
    await settle(state);
    expect(state.cancel).not.toHaveBeenCalled();
    expect(state.onError).toHaveBeenCalledOnce();
  });

  it("cancelling everything stops the capture, drops every pending dictation and removes each recording", async () => {
    const state = setup();
    const late = gate<ReturnType<typeof said>>();
    state.transcribe.mockReturnValueOnce(late.promise);
    await dictate(state);
    await vi.waitFor(() => expect(state.transcribe).toHaveBeenCalled());
    await dictate(state);
    state.controller.press();
    await settle(state, "recording");
    const cancelled = state.controller.cancel();
    late.open(said("Do not insert this"));
    await cancelled;
    expect(state.cancel).toHaveBeenCalledOnce();
    expect(state.insert).not.toHaveBeenCalled();
    expect(state.onTranscript).not.toHaveBeenCalled();
    expect(state.onError).not.toHaveBeenCalled();
    expect(state.discard.mock.calls).toEqual([
      ["/tmp/dictation-1.wav"],
      ["/tmp/dictation-2.wav"],
    ]);
    expect(
      state.onJobFinished.mock.calls.map(([job]) => job.cancelled),
    ).toEqual([true, true]);
    expect(status(state)).toEqual({
      phase: "idle",
      capturing: false,
      pending: 0,
    });
    expect(state.onStatus.mock.lastCall?.[1]).toBe("cancelled");
  });

  it("keeps the transcript recoverable when the focused field changed", async () => {
    const state = setup();
    state.insert.mockRejectedValueOnce(new Error("Focus changed"));
    state.controller.press();
    state.controller.release();
    await settle(state);
    expect(state.onTranscript).toHaveBeenCalledWith("안녕하세요, world.");
    expect(state.onError).toHaveBeenCalledOnce();
    expect(state.discard).toHaveBeenCalledOnce();
    expect(state.onStatus.mock.lastCall?.slice(1, 3)).toEqual([
      "failed",
      { step: "insert", error: new Error("Focus changed") },
    ]);
  });

  it("cleans up failed and silent transcriptions without inserting", async () => {
    for (const [transcript, errors] of [
      [Promise.reject(new Error("Network unavailable")), 1],
      [Promise.resolve(said("  ")), 0],
    ] as const) {
      const state = setup();
      state.transcribe.mockReturnValueOnce(transcript);
      state.controller.press();
      state.controller.release();
      await settle(state);
      expect(state.insert).not.toHaveBeenCalled();
      expect(state.discard).toHaveBeenCalledOnce();
      expect(state.onError).toHaveBeenCalledTimes(errors);
      expect(state.onStatus.mock.lastCall?.[2]?.step ?? null).toBe(
        errors ? "transcribe" : null,
      );
    }
  });

  it("ends a dictation without speech quietly, never transcribing a recording that holds none", async () => {
    const state = setup();
    state.stop.mockResolvedValueOnce({
      filePath: "/tmp/silent.wav",
      durationMs: 800,
      transcript: null,
      speech: "none",
    });
    await dictate(state);
    await settle(state);
    expect(state.transcribe).not.toHaveBeenCalled();
    expect(state.insert).not.toHaveBeenCalled();
    expect(state.onError).not.toHaveBeenCalled();
    expect(state.onStatus.mock.lastCall?.[1]).toBe("cancelled");
    expect(state.onJobFinished).toHaveBeenLastCalledWith(
      expect.objectContaining({ cancelled: false, error: null }),
    );
  });

  it("hands every finished dictation, silent ones included, to history before its audio is removed", async () => {
    const state = setup();
    const finished = gate<{ claimedAudio: boolean }>();
    state.onJobFinished.mockReturnValueOnce(finished.promise);
    state.transcribe.mockResolvedValueOnce(said(" "));
    await dictate(state);
    await vi.waitFor(() => expect(state.onJobFinished).toHaveBeenCalled());
    expect(state.onJobFinished).toHaveBeenLastCalledWith({
      id: expect.any(String),
      createdAt: expect.any(String),
      durationMs: 1_000,
      context: "capture",
      provider: "deepgram",
      model: "nova-3",
      language: "ko,en",
      rawText: "",
      finalText: "",
      inserted: false,
      cancelled: false,
      keepAudio: false,
      audioPath: "/tmp/dictation-1.wav",
      error: null,
      raw: false,
      transcribeMs: expect.any(Number),
      refineMs: null,
    });
    expect(state.discard).not.toHaveBeenCalled();
    finished.open({ claimedAudio: false });
    await vi.waitFor(() =>
      expect(state.discard).toHaveBeenCalledWith("/tmp/dictation-1.wav"),
    );

    await dictate(state);
    await settle(state);
    expect(state.onJobFinished).toHaveBeenLastCalledWith(
      expect.objectContaining({
        rawText: "안녕하세요, world.",
        finalText: "안녕하세요, world.",
        inserted: true,
        audioPath: "/tmp/dictation-2.wav",
        error: null,
      }),
    );
  });

  it("leaves a recording history took alone, and still removes one when history fails without breaking the queue", async () => {
    const state = setup();
    state.onJobFinished
      .mockResolvedValueOnce({ claimedAudio: true })
      .mockRejectedValueOnce(new Error("database is locked"));
    await dictate(state);
    await dictate(state);
    await dictate(state);
    await settle(state);
    expect(state.insert).toHaveBeenCalledTimes(3);
    expect(state.discard.mock.calls).toEqual([
      ["/tmp/dictation-2.wav"],
      ["/tmp/dictation-3.wav"],
    ]);
    expect(state.onError).toHaveBeenCalledOnce();
  });

  it("keeps a dictation recording past the old five-minute cap", async () => {
    vi.useFakeTimers();
    const state = setup();
    state.controller.press();
    await settle(state, "recording");
    await vi.advanceTimersByTimeAsync(30 * 60_000);
    expect(state.stop).not.toHaveBeenCalled();
    state.controller.release();
    await settle(state);
    expect(state.stop).toHaveBeenCalledOnce();
    expect(state.insert).toHaveBeenCalledOnce();
  });

  it("starts a new dictation while the last one transcribes and inserts both in the order they were made", async () => {
    const state = setup();
    const first = gate<ReturnType<typeof said>>();
    state.transcribe
      .mockReturnValueOnce(first.promise)
      .mockResolvedValueOnce(said("Second."));
    state.start
      .mockResolvedValueOnce("first-capture")
      .mockResolvedValueOnce("second-capture");
    await dictate(state);
    await vi.waitFor(() => expect(state.transcribe).toHaveBeenCalled());
    state.controller.press();
    await settle(state, "recording");
    expect(status(state)).toEqual({
      phase: "recording",
      capturing: true,
      pending: 1,
    });
    first.open(said("First."));
    await new Promise((resolve) => setTimeout(resolve));
    // The earlier text waits for the capture in progress to end.
    expect(state.insert).not.toHaveBeenCalled();
    state.controller.release();
    await settle(state);
    expect(state.insert.mock.calls.map(([text]) => text)).toEqual([
      "First.",
      "Second.",
    ]);
    expect(
      state.onJobFinished.mock.calls.map(([job]) => [
        job.context,
        job.finalText,
      ]),
    ).toEqual([
      ["first-capture", "First."],
      ["second-capture", "Second."],
    ]);
    expect(state.onError).not.toHaveBeenCalled();
  });

  it("escape cancels only the capture in progress, never a dictation already accepted", async () => {
    const state = setup();
    const first = gate<ReturnType<typeof said>>();
    state.transcribe.mockReturnValueOnce(first.promise);
    await dictate(state);
    await vi.waitFor(() => expect(state.transcribe).toHaveBeenCalled());
    state.controller.press();
    await settle(state, "recording");
    await state.controller.cancelCapture();
    expect(state.cancel).toHaveBeenCalledOnce();
    expect(status(state)).toEqual({
      phase: "transcribing",
      capturing: false,
      pending: 1,
    });
    first.open(said("Five minutes of thought."));
    await settle(state);
    expect(state.insert.mock.calls.map(([text]) => text)).toEqual([
      "Five minutes of thought.",
    ]);
    expect(state.onStatus.mock.lastCall?.[1]).toBe("completed");
  });

  it("carries on with the next dictation after one fails", async () => {
    const state = setup();
    let fail!: (error: Error) => void;
    state.transcribe
      .mockReturnValueOnce(
        new Promise((_resolve, reject) => {
          fail = reject;
        }),
      )
      .mockResolvedValueOnce(said("Second."));
    await dictate(state);
    await dictate(state);
    fail(new Error("Network unavailable"));
    await settle(state);
    expect(state.onError).toHaveBeenCalledOnce();
    expect(state.insert.mock.calls.map(([text]) => text)).toEqual(["Second."]);
    expect(state.discard).toHaveBeenCalledTimes(2);
  });

  /** A CLI waiting for the sixth one's text waited for good. */
  it("refuses a sixth pending dictation before opening the microphone, leaving the others intact and telling what asked for it", async () => {
    const state = setup();
    const onCaptureDropped = vi.fn();
    const controller = new DictationController<string, string>({
      ...state,
      onCaptureDropped,
    });
    const backlog = gate<void>();
    state.transcribe.mockImplementation(async () => {
      await backlog.promise;
      return said("Queued.");
    });
    for (let count = 1; count <= 5; count++) {
      controller.press();
      await settle(state, "recording");
      controller.release();
      await vi.waitFor(() => expect(status(state)?.pending).toBe(count));
    }
    controller.press({ request: "print" });
    await vi.waitFor(() => expect(state.onError).toHaveBeenCalled());
    expect(state.start).toHaveBeenCalledTimes(5);
    expect(state.onError).toHaveBeenCalledWith(
      expect.objectContaining({
        message: expect.stringMatching(/try again/iu),
      }),
    );
    expect(onCaptureDropped).toHaveBeenCalledWith("print");
    backlog.open();
    await settle(state);
    expect(state.insert).toHaveBeenCalledTimes(5);
  });

  it("hands a capture's request to its start and reports it dropped when cancelled before a job", async () => {
    const state = setup();
    const onCaptureDropped = vi.fn();
    const controller = new DictationController<string, string>({
      ...state,
      onCaptureDropped,
    });
    controller.press({ request: "print-1" });
    await vi.waitFor(() => expect(status(state)?.phase).toBe("recording"));
    expect(state.start.mock.lastCall?.[2]).toBe("print-1");
    controller.abandon((request) => request === "print-0");
    await controller.cancelCapture();
    expect(onCaptureDropped).toHaveBeenCalledWith("print-1");

    controller.press({ request: "print-2" });
    await vi.waitFor(() => expect(status(state)?.phase).toBe("recording"));
    controller.release();
    await settle(state);
    expect(onCaptureDropped).not.toHaveBeenCalledWith("print-2");
  });

  // Without an answer the CLI waited for good, and dictation never started
  // again until the app did.
  it("ends everything when the core can't be reached, and attaches again on the next press", async () => {
    const state = setup();
    const onCaptureDropped = vi.fn();
    const controller = new DictationController<string, string>({
      ...state,
      onCaptureDropped,
    });
    controller.press({ request: "print" });
    await settle(state, "recording");
    const [signal] = state.start.mock.lastCall!;
    vi.spyOn(commands, "dispatchDictation").mockRejectedValueOnce(
      new Error("gone"),
    );
    controller.release();
    await settle(state);
    expect(onCaptureDropped).toHaveBeenCalledWith("print");
    expect(signal.aborted).toBe(true);
    expect(state.onError).toHaveBeenCalledOnce();

    controller.press();
    await settle(state, "recording");
    controller.release();
    await settle(state);
    expect(state.insert).toHaveBeenCalledOnce();
  });

  it("stops for good once another window took dictation over", async () => {
    const state = setup();
    state.controller.press();
    await settle(state, "recording");
    await attach();
    const cancelled = state.controller.cancel();
    await settle(state);
    await cancelled;
    expect(await state.controller.control("start")).toBe(false);
    expect(state.start).toHaveBeenCalledOnce();
  });
});

describe("the core these tests run with", () => {
  // These tests prove nothing about the app unless it does what the Rust
  // core does.
  it("answers every recorded event as crates/dictation-runtime does", () => {
    const vectors = readFileSync(
      process.env.DICTATION_VECTORS ??
        resolve(
          import.meta.dirname,
          "../../../../crates/dictation-runtime/tests/vectors.jsonl",
        ),
      "utf8",
    );
    for (const [walk, line] of vectors.trim().split(/\r?\n/u).entries()) {
      const core = new TestDictationCore();
      const steps = JSON.parse(line) as [DictationEvent, DictationEffect[]][];
      for (const [step, [event, effects]] of steps.entries())
        expect(core.reduce(event), `walk ${walk + 1}, step ${step}`).toEqual(
          effects,
        );
    }
  });
});
