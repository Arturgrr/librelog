import { beforeEach, describe, expect, test, vi } from "vitest";

import { EMPTY_BATCH_TRANSCRIPT_ERROR } from "./batch";
import { recoverRunningBatchSessions, runBatchSession } from "./general-batch";

import { BatchResponseProcessingError } from "~/stt/batch-response-processing-error";

const {
  listTranscriptionSessionsMock,
  listenMock,
  playCompletionSoundMock,
  startTranscriptionMock,
  stopTranscriptionMock,
} = vi.hoisted(() => ({
  listTranscriptionSessionsMock: vi.fn(),
  listenMock: vi.fn(),
  playCompletionSoundMock: vi.fn(),
  startTranscriptionMock: vi.fn(),
  stopTranscriptionMock: vi.fn(),
}));

vi.mock("~/shared/completion-sound", () => ({
  playCompletionSound: playCompletionSoundMock,
}));

vi.mock("@anlg/plugin-transcription", () => ({
  events: {
    transcriptionEvent: {
      listen: listenMock,
    },
  },
  commands: {
    listTranscriptionSessions: listTranscriptionSessionsMock,
    startTranscription: startTranscriptionMock,
    stopTranscription: stopTranscriptionMock,
  },
}));

const result = {
  words: [
    {
      text: " hello",
      start_ms: 0,
      end_ms: 400,
      channel: 0,
      metadata: { timing: { source: "provider_word" } },
    },
  ],
  language: null,
  speaker_separation_error: null,
};

const params = {
  session_id: "session-1",
  provider: "deepgram" as const,
  file_path: "/tmp/session.wav",
  base_url: "",
  api_key: "",
};

const makeStore = (overrides: Record<string, unknown> = {}) => ({
  batch: {} as Record<string, { percentage: number; recovered?: boolean }>,
  batchPersist: {},
  handleBatchStarted: vi.fn(),
  handleBatchRecovered: vi.fn(),
  handleBatchResult: vi.fn(() => true),
  handleBatchCompleted: vi.fn(),
  clearBatchPersist: vi.fn(),
  clearBatchSession: vi.fn(),
  handleBatchProgress: vi.fn(),
  handleBatchFailed: vi.fn(),
  handleBatchStopped: vi.fn(),
  updateBatchProgress: vi.fn(),
  setBatchPersist: vi.fn(),
  ...overrides,
});

/** Starts natively, then the job tells `events`. */
const mockJob = (events: Record<string, unknown>[], type = "started") => {
  let emit!: (event: { payload: unknown }) => void;
  listenMock.mockImplementation(async (handler) => {
    emit = handler;
    return vi.fn();
  });
  startTranscriptionMock.mockImplementation(async () => {
    queueMicrotask(() => {
      for (const event of events)
        emit({ payload: { session_id: "session-1", ...event } });
    });
    return { status: "ok", data: { type } };
  });
};

describe("runBatchSession", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  test.each(["ok", "error"])(
    "handles an aborted %s startup as cancellation",
    async (status) => {
      const abort = new AbortController();
      let resolveStart!: (value: unknown) => void;
      listenMock.mockResolvedValue(vi.fn());
      startTranscriptionMock.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveStart = resolve;
          }),
      );
      stopTranscriptionMock.mockResolvedValue({ status: "ok", data: null });
      const store = makeStore();
      const run = runBatchSession(() => store, "session-1", params, {
        signal: abort.signal,
      });
      const rejected = expect(run).rejects.toThrow("Transcription stopped.");
      await Promise.resolve();
      await Promise.resolve();
      abort.abort();
      resolveStart(
        status === "ok"
          ? { status: "ok", data: { type: "started" } }
          : { status: "error", error: "failed" },
      );
      await rejected;
      expect(store.handleBatchStopped).toHaveBeenCalledWith("session-1");
      expect(stopTranscriptionMock).toHaveBeenCalledTimes(
        status === "ok" ? 1 : 0,
      );
    },
  );

  test.each(["started", "following"])(
    "a run that is %s mirrors progress and hands over the result",
    async (type) => {
      mockJob(
        [
          { type: "started" },
          { type: "progress", percentage: 0.42 },
          { type: "completed", result },
        ],
        type,
      );
      const store = makeStore();

      await runBatchSession(() => store, "session-1", params);

      expect(startTranscriptionMock).toHaveBeenCalledWith(params, false);
      expect(store.handleBatchProgress).toHaveBeenCalledWith("session-1", 0.42);
      expect(store.handleBatchResult).toHaveBeenCalledWith("session-1", result);
      expect(store.clearBatchPersist).toHaveBeenCalledWith("session-1");
      expect(store.clearBatchSession).toHaveBeenCalledWith("session-1");
      expect(store.handleBatchFailed).not.toHaveBeenCalled();
    },
  );

  test("a recovered run takes the result that was kept for it", async () => {
    listenMock.mockResolvedValue(vi.fn());
    startTranscriptionMock.mockResolvedValue({
      status: "ok",
      data: { type: "completed", result },
    });
    const store = makeStore({
      batch: { "session-1": { percentage: 1, recovered: true } },
    });

    await runBatchSession(() => store, "session-1", params);

    expect(startTranscriptionMock).toHaveBeenCalledWith(params, true);
    expect(store.handleBatchResult).toHaveBeenCalledWith("session-1", result);
  });

  test.each([
    { notifyOnCompletion: undefined, expectedSounds: 1 },
    { notifyOnCompletion: false, expectedSounds: 0 },
  ])(
    "plays $expectedSounds completion sounds when notifyOnCompletion is $notifyOnCompletion",
    async ({ notifyOnCompletion, expectedSounds }) => {
      mockJob([{ type: "completed", result }]);
      await runBatchSession(() => makeStore(), "session-1", params, {
        notifyOnCompletion,
      });
      expect(playCompletionSoundMock).toHaveBeenCalledTimes(expectedSounds);
    },
  );

  test.each([true, false])(
    "a result that can't be kept is terminal (empty=%s)",
    async (empty) => {
      mockJob([{ type: "completed", result }]);
      const processingError = new Error("disk full");
      const store = makeStore({
        handleBatchResult: vi.fn(() => {
          if (empty) return false;
          throw processingError;
        }),
      });

      await expect(
        runBatchSession(() => store, "session-1", params),
      ).rejects.toMatchObject(
        empty
          ? { message: EMPTY_BATCH_TRANSCRIPT_ERROR }
          : {
              name: BatchResponseProcessingError.name,
              cause: processingError,
            },
      );

      expect(store.handleBatchFailed).toHaveBeenCalledWith(
        "session-1",
        empty ? EMPTY_BATCH_TRANSCRIPT_ERROR : "disk full",
      );
      expect(store.clearBatchPersist).toHaveBeenCalledWith("session-1");
      expect(store.clearBatchSession).not.toHaveBeenCalled();
    },
  );

  test("rejects when the transcription is stopped", async () => {
    mockJob([{ type: "stopped" }]);
    const store = makeStore();

    await expect(
      runBatchSession(() => store, "session-1", params),
    ).rejects.toThrow("Transcription stopped.");

    expect(store.handleBatchStopped).toHaveBeenCalledWith("session-1");
    expect(store.handleBatchFailed).not.toHaveBeenCalled();
    expect(store.clearBatchSession).not.toHaveBeenCalled();
  });

  test.each(["timed_out", "direct_request_failed"] as const)(
    "reports provider failure %s",
    async (code) => {
      mockJob([{ type: "failed", code, error: "no progress" }]);
      const store = makeStore();

      await expect(
        runBatchSession(() => store, "session-1", params),
      ).rejects.toBe("no progress");

      expect(store.handleBatchFailed).toHaveBeenCalledWith(
        "session-1",
        "no progress",
        code === "timed_out" ? "timed_out" : "failed",
        code,
      );
    },
  );

  test("reports a start Rust refuses", async () => {
    listenMock.mockResolvedValue(vi.fn());
    startTranscriptionMock.mockResolvedValue({
      status: "error",
      error: "batch error: session already running",
    });
    const store = makeStore();

    await expect(
      runBatchSession(() => store, "session-1", params),
    ).rejects.toBe("batch error: session already running");
    expect(store.handleBatchFailed).toHaveBeenCalled();
  });
});

describe("batch recovery after reload", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  test("does not recover a batch that finished while sessions were listed", async () => {
    let emit!: (event: { payload: unknown }) => void;
    const unlisten = vi.fn();
    listenMock.mockImplementation(async (handler) => {
      emit = handler;
      return unlisten;
    });
    listTranscriptionSessionsMock.mockImplementation(async () => {
      emit({ payload: { type: "stopped", session_id: "orphan" } });
      return {
        status: "ok",
        data: [
          { session_id: "orphan", file_path: "/tmp/b.wav", started_at_ms: 0 },
        ],
      };
    });
    const store = makeStore();

    await recoverRunningBatchSessions(() => store);

    expect(store.handleBatchRecovered).not.toHaveBeenCalled();
    expect(unlisten).toHaveBeenCalledOnce();
  });

  test("still resumes a resumable batch that completed while sessions were listed", async () => {
    let emit!: (event: { payload: unknown }) => void;
    listenMock.mockImplementation(async (handler) => {
      emit = handler;
      return vi.fn();
    });
    const session = {
      session_id: "session-1",
      file_path: "/tmp/a.wav",
      provider: "soniqo",
      model: "whisper",
      started_at_ms: 0,
      resume_context: '{"promotion":"whole_session"}',
      completed: false,
    };
    listTranscriptionSessionsMock.mockImplementation(async () => {
      emit({ payload: { type: "completed", session_id: "session-1" } });
      return { status: "ok", data: [session] };
    });
    const store = makeStore();
    const onResumable = vi.fn();

    await recoverRunningBatchSessions(() => store, onResumable);

    expect(store.handleBatchRecovered).toHaveBeenCalledWith("session-1");
    expect(store.handleBatchCompleted).toHaveBeenCalledWith("session-1");
    expect(onResumable).toHaveBeenCalledWith([session]);
  });

  test("marks running Rust batches as recovered and tracks their terminal state", async () => {
    let emit!: (event: { payload: unknown }) => void;
    const unlisten = vi.fn();
    listenMock.mockImplementation(async (handler) => {
      emit = handler;
      return unlisten;
    });
    listTranscriptionSessionsMock.mockResolvedValue({
      status: "ok",
      data: [
        { session_id: "known", file_path: "/tmp/a.wav", started_at_ms: 0 },
        { session_id: "orphan", file_path: "/tmp/b.wav", started_at_ms: 0 },
      ],
    });
    const store = makeStore({
      batch: { known: { percentage: 0.5 } },
    });
    store.handleBatchRecovered.mockImplementation((sessionId: string) => {
      store.batch[sessionId] = { percentage: 0, recovered: true };
    });

    await recoverRunningBatchSessions(() => store);

    expect(store.handleBatchRecovered).toHaveBeenCalledTimes(1);
    expect(store.handleBatchRecovered).toHaveBeenCalledWith("orphan");

    emit({
      payload: {
        type: "failed",
        session_id: "orphan",
        code: "timed_out",
        error: "timed out",
      },
    });

    expect(store.handleBatchFailed).toHaveBeenCalledWith(
      "orphan",
      "timed out",
      "timed_out",
      "timed_out",
    );
    expect(unlisten).toHaveBeenCalledOnce();
  });

  test("keeps resumable batches recovered through completion", async () => {
    let emit!: (event: { payload: unknown }) => void;
    const unlisten = vi.fn();
    listenMock.mockImplementation(async (handler) => {
      emit = handler;
      return unlisten;
    });
    const running = {
      session_id: "running",
      file_path: "/tmp/a.wav",
      started_at_ms: 0,
      resume_context: '{"promotion":"whole_session"}',
      completed: false,
    };
    const done = {
      session_id: "done",
      file_path: "/tmp/b.wav",
      started_at_ms: 0,
      resume_context: '{"promotion":"whole_session"}',
      completed: true,
    };
    const unclaimed = {
      session_id: "unclaimed",
      file_path: "/tmp/c.wav",
      started_at_ms: 0,
      resume_context: null,
      completed: true,
    };
    listTranscriptionSessionsMock.mockResolvedValue({
      status: "ok",
      data: [done, running, unclaimed],
    });
    const store = makeStore();
    store.handleBatchRecovered.mockImplementation((sessionId: string) => {
      store.batch[sessionId] = { percentage: 0, recovered: true };
    });
    const onResumable = vi.fn();

    await recoverRunningBatchSessions(() => store, onResumable);

    expect(onResumable).toHaveBeenCalledWith([done, running]);
    expect(store.handleBatchRecovered).not.toHaveBeenCalledWith("unclaimed");
    expect(store.handleBatchCompleted).toHaveBeenCalledWith("done");

    emit({
      payload: {
        type: "completed",
        session_id: "running",
        result,
      },
    });

    expect(store.handleBatchCompleted).toHaveBeenCalledWith("running");
    expect(store.clearBatchSession).not.toHaveBeenCalled();
    expect(unlisten).toHaveBeenCalledOnce();
  });

  test("stops tracking once a recovered batch is adopted by a new run", async () => {
    let emit!: (event: { payload: unknown }) => void;
    const unlisten = vi.fn();
    listenMock.mockImplementation(async (handler) => {
      emit = handler;
      return unlisten;
    });
    listTranscriptionSessionsMock.mockResolvedValue({
      status: "ok",
      data: [
        { session_id: "orphan", file_path: "/tmp/b.wav", started_at_ms: 0 },
      ],
    });
    const store = makeStore();
    store.handleBatchRecovered.mockImplementation((sessionId: string) => {
      store.batch[sessionId] = { percentage: 0, recovered: true };
    });

    await recoverRunningBatchSessions(() => store);
    store.batch.orphan = { percentage: 0 };
    emit({ payload: { type: "stopped", session_id: "orphan" } });

    expect(store.handleBatchStopped).not.toHaveBeenCalled();
    expect(unlisten).toHaveBeenCalledOnce();
  });
});
