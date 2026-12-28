import { APICallError } from "ai";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { commands as localApiCommands } from "@anlg/plugin-local-api";
import { toast } from "@anlg/ui/components/ui/toast";

import { createAITaskStore } from ".";
import { coreModel } from "./executor";
import { getAIErrorSource } from "./shared/error-source";
import { TASK_CONFIGS } from "./task-configs";
import {
  AITaskInterruptedError,
  extractUnderlyingError,
  isRetryableAIError,
  MAX_AI_TASK_STREAM_CHARACTERS,
  MAX_RETAINED_AI_TASKS,
} from "./tasks";
import { TestAITaskCore } from "./tasks-test-core";

const mocks = vi.hoisted(() => ({
  getStoredSettingValues: vi.fn(async () => ({
    values: {},
    hasValues: new Set(),
  })),
}));

vi.mock("~/settings/queries", () => ({
  getStoredSettingValues: mocks.getStoredSettingValues,
}));

vi.mock("@anlg/plugin-local-api", async (importOriginal) => {
  const original =
    await importOriginal<typeof import("@anlg/plugin-local-api")>();
  const { TestAITaskCore } = await import("./tasks-test-core");
  return {
    ...original,
    commands: { ...original.commands, ...TestAITaskCore.commands() },
  };
});

const originalEnhanceConfig = { ...TASK_CONFIGS.enhance };

beforeEach(() => {
  mocks.getStoredSettingValues.mockReset();
  mocks.getStoredSettingValues.mockResolvedValue({
    values: {},
    hasValues: new Set(),
  });
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  Object.assign(TASK_CONFIGS.enhance, originalEnhanceConfig);
});

describe("createTasksSlice", () => {
  it("answers every recorded event as crates/ai-task-runtime does", () => {
    const vectors = readFileSync(
      resolve(
        import.meta.dirname,
        "../../../../../../crates/ai-task-runtime/tests/vectors.jsonl",
      ),
      "utf8",
    );
    for (const walk of vectors.trim().split("\n")) {
      const core = new TestAITaskCore();
      for (const [event, effects] of JSON.parse(walk)) {
        expect(core.reduce(event)).toEqual(effects);
      }
    }
  });

  it("shows another window's tasks, the newest ones and capped", () => {
    const store = createAITaskStore();
    store.getState().syncRemoteTasks(
      Object.fromEntries(
        Array.from({ length: MAX_RETAINED_AI_TASKS + 1 }, (_, index) => [
          `summary-${index}-enhance`,
          {
            taskType: "enhance" as const,
            status: "generating" as const,
            streamedText: "x".repeat(
              index === MAX_RETAINED_AI_TASKS
                ? MAX_AI_TASK_STREAM_CHARACTERS + 1
                : 1,
            ),
            currentStep: { type: "generating" as const },
          },
        ]),
      ),
    );

    const { tasks } = store.getState();
    expect(Object.keys(tasks)).toHaveLength(MAX_RETAINED_AI_TASKS);
    expect(tasks["summary-0-enhance"]).toBeUndefined();
    const newest = tasks[`summary-${MAX_RETAINED_AI_TASKS}-enhance`];
    expect(newest).toMatchObject({
      status: "generating",
      currentStep: { type: "generating" },
    });
    expect(newest?.streamedText).toHaveLength(MAX_AI_TASK_STREAM_CHARACTERS);
  });

  it("shows what was asked for at once and lets only the latest run write", async () => {
    const store = createAITaskStore();
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.transformArgs = vi.fn(async (args) => args as any);
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* ({ args }) {
      yield { type: "text-delta", text: (args as any).instruction } as any;
    });
    TASK_CONFIGS.enhance.onSuccess = undefined;
    const taskId = "note-1-enhance" as const;
    const generate = (instruction: string) =>
      store.getState().generate(taskId, {
        model: {} as any,
        taskType: "enhance",
        args: { sessionId: "session-1", enhancedNoteId: "note-1", instruction },
      });
    const statuses: (string | undefined)[] = [];
    const status = () => store.getState().tasks[taskId]?.status;

    const first = generate("first");
    expect(status()).toBe("generating");
    await generate("ignored");
    store.getState().reset(taskId);
    expect(status()).toBe("idle");
    store.subscribe(() => statuses.push(status()));
    const second = generate("second");
    await Promise.all([first, second]);

    expect(store.getState().tasks[taskId]).toMatchObject({
      status: "success",
      streamedText: "second",
    });
    // What the first run still answers never shows.
    expect(new Set(statuses)).toEqual(new Set(["generating", "success"]));
  });

  it("fails the task when the core can't be reached, and starts over next time", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const store = createAITaskStore();
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.transformArgs = vi.fn(async (args) => args as any);
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* () {
      yield { type: "text-delta", text: "Summary" } as any;
    });
    TASK_CONFIGS.enhance.onSuccess = undefined;
    const taskId = "note-1-enhance" as const;
    const generate = () =>
      store.getState().generate(taskId, {
        model: {} as any,
        taskType: "enhance",
        args: { sessionId: "session-1", enhancedNoteId: "note-1" },
      });

    vi.spyOn(localApiCommands, "dispatchAiTasks").mockRejectedValueOnce(
      new Error("gone"),
    );
    await generate();
    expect(store.getState().tasks[taskId]).toMatchObject({
      status: "error",
      error: expect.objectContaining({ message: "gone" }),
    });
    expect(store.getState().tasks[taskId]?.error).toBeInstanceOf(
      AITaskInterruptedError,
    );

    await generate();
    expect(store.getState().tasks[taskId]?.status).toBe("success");
  });

  it("takes the core back from another window and loses only what was under way", async () => {
    const store = createAITaskStore();
    let finish = () => {};
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.transformArgs = vi.fn(async (args) => args as any);
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* ({ args }) {
      if ((args as any).enhancedNoteId === "under-way") {
        await new Promise<void>((resolve) => (finish = resolve));
      }
      yield { type: "text-delta", text: "Summary" } as any;
    });
    TASK_CONFIGS.enhance.onSuccess = undefined;
    const generate = (noteId: string) =>
      store.getState().generate(`${noteId}-enhance`, {
        model: {} as any,
        taskType: "enhance",
        args: { sessionId: "session-1", enhancedNoteId: noteId },
      });
    const status = (noteId: string) =>
      store.getState().tasks[`${noteId}-enhance`]?.status;

    await generate("before");
    const underWay = generate("under-way");
    await vi.waitFor(() =>
      expect(TASK_CONFIGS.enhance.executeWorkflow).toHaveBeenCalledTimes(2),
    );
    await localApiCommands.attachAiTasks();
    await Promise.all([generate("after"), underWay]);

    expect(status("before")).toBe("success");
    expect(status("after")).toBe("success");
    expect(store.getState().tasks["under-way-enhance"]).toMatchObject({
      status: "error",
      error: expect.any(AITaskInterruptedError),
    });
    finish();
  });

  it("ends only the task whose effect could not be carried out", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    vi.spyOn(console, "warn").mockImplementation(() => {});
    vi.spyOn(toast, "warning").mockImplementationOnce(() => {
      throw new Error("no toaster");
    });
    const store = createAITaskStore();
    const broken = { provider: "openai.chat", modelId: "broken" } as any;
    let finish = () => {};
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.transformArgs = vi.fn(async (args) => args as any);
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* ({ model }) {
      if (model === broken) throw new Error("model gone");
      await new Promise<void>((resolve) => (finish = resolve));
      yield { type: "text-delta", text: "Summary" } as any;
    });
    TASK_CONFIGS.enhance.onSuccess = undefined;
    const generate = (noteId: string, model: any) =>
      store.getState().generate(`${noteId}-enhance`, {
        model,
        fallback: {
          model: { provider: "ollama.chat", modelId: "backup" } as any,
          llm: { provider: "ollama", model: "backup" },
        },
        taskType: "enhance",
        args: { sessionId: "session-1", enhancedNoteId: noteId },
      });
    const task = (noteId: string) =>
      store.getState().tasks[`${noteId}-enhance`];

    const other = generate("other", {});
    await vi.waitFor(() =>
      expect(TASK_CONFIGS.enhance.executeWorkflow).toHaveBeenCalledOnce(),
    );
    await generate("failing", broken);
    expect(task("failing")).toMatchObject({
      status: "error",
      error: expect.objectContaining({ message: "no toaster" }),
    });
    finish();
    await other;
    expect(task("other")?.status).toBe("success");
    expect(task("failing")?.status).toBe("error");

    // The core let go of it too, so it can be asked for again.
    const again = generate("failing", {});
    await vi.waitFor(() =>
      expect(TASK_CONFIGS.enhance.executeWorkflow).toHaveBeenCalledTimes(3),
    );
    finish();
    await again;
    expect(task("failing")?.status).toBe("success");
  });

  it("writes with the fallback model after a failure, never after a cancel", async () => {
    const store = createAITaskStore();

    const main = { provider: "openai.chat", modelId: "main" } as any;
    const fallback = {
      model: { provider: "ollama.chat", modelId: "backup" } as any,
      llm: { provider: "ollama", model: "backup" },
    };
    const used: string[] = [];
    let cancelFirst = false;
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.transformArgs = vi.fn(async (args) => args as any);
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* ({ model }) {
      used.push((model as any).modelId);
      if (model === main) {
        yield { type: "text-delta", text: "Half a summ" } as any;
        if (cancelFirst) store.getState().cancel("note-2-enhance");
        throw new Error("model gone");
      }
      yield { type: "text-delta", text: "Whole summary" } as any;
    });
    const onSuccess = vi.fn();
    TASK_CONFIGS.enhance.onSuccess = onSuccess;
    const run = (noteId: string) =>
      store.getState().generate(`${noteId}-enhance`, {
        model: main,
        fallback,
        taskType: "enhance",
        args: { sessionId: "session-1", enhancedNoteId: noteId },
      });

    await run("note-1");
    expect(store.getState().tasks["note-1-enhance"]).toMatchObject({
      status: "success",
      streamedText: "Whole summary",
    });
    expect(onSuccess).toHaveBeenCalledWith(
      expect.objectContaining({
        fallback: fallback.llm,
        transformedArgs: expect.objectContaining({ llm: fallback.llm }),
      }),
    );

    used.length = 0;
    cancelFirst = true;
    await run("note-2");
    expect(used).toEqual(["main"]);
    expect(store.getState().tasks["note-2-enhance"]?.status).toBe("idle");
  });

  it("keeps a task generating until onSuccess finishes", async () => {
    const store = createAITaskStore();

    let resolveOnSuccess: () => void;
    const onSuccessStarted = new Promise<void>((resolve) => {
      TASK_CONFIGS.enhance.onSuccess = vi.fn(async () => {
        resolve();
        await new Promise<void>((innerResolve) => {
          resolveOnSuccess = innerResolve;
        });
      });
    });

    TASK_CONFIGS.enhance.transformArgs = vi.fn(async () => ({}) as any);
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* () {
      yield { type: "text-delta", text: "Generated summary" } as any;
    });

    const taskId = "session-1-enhance" as const;
    const promise = store.getState().generate(taskId, {
      model: {} as any,
      taskType: "enhance",
      args: {
        sessionId: "session-1",
        enhancedNoteId: "note-1",
      },
    });

    await onSuccessStarted;

    expect(store.getState().tasks[taskId]).toMatchObject({
      status: "generating",
      streamedText: "Generated summary",
    });

    resolveOnSuccess!();
    await promise;

    expect(store.getState().tasks[taskId]).toMatchObject({
      status: "success",
      streamedText: "Generated summary",
    });
  });

  it("does not mark a task successful when it is cancelled during onSuccess", async () => {
    const store = createAITaskStore();

    let resolveOnSuccess: () => void;
    const onSuccessStarted = new Promise<void>((resolve) => {
      TASK_CONFIGS.enhance.onSuccess = vi.fn(async () => {
        resolve();
        await new Promise<void>((innerResolve) => {
          resolveOnSuccess = innerResolve;
        });
      });
    });

    TASK_CONFIGS.enhance.transformArgs = vi.fn(async () => ({}) as any);
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* () {
      yield { type: "text-delta", text: "Generated summary" } as any;
    });

    const taskId = "session-1-enhance" as const;
    const promise = store.getState().generate(taskId, {
      model: {} as any,
      taskType: "enhance",
      args: {
        sessionId: "session-1",
        enhancedNoteId: "note-1",
      },
    });

    await onSuccessStarted;
    store.getState().cancel(taskId);
    resolveOnSuccess!();
    await promise;

    expect(store.getState().tasks[taskId]).toMatchObject({
      status: "idle",
    });
  });

  it("marks a task failed when durable post-processing fails", async () => {
    const store = createAITaskStore();

    TASK_CONFIGS.enhance.transformArgs = vi.fn(async () => ({}) as any);
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* () {
      yield { type: "text-delta", text: "Generated summary" } as any;
    });
    TASK_CONFIGS.enhance.onSuccess = vi.fn(async () => {
      throw new Error("database write failed");
    });

    const taskId = "session-1-enhance" as const;
    await store.getState().generate(taskId, {
      model: {} as any,
      taskType: "enhance",
      args: { sessionId: "session-1", enhancedNoteId: "note-1" },
    });

    expect(store.getState().tasks[taskId]).toMatchObject({
      status: "error",
      streamedText: "",
      error: expect.objectContaining({ message: "database write failed" }),
    });
  });

  it("retries database contention before starting generation", async () => {
    vi.useFakeTimers();
    const store = createAITaskStore();

    TASK_CONFIGS.enhance.transformArgs = vi
      .fn()
      .mockRejectedValueOnce(
        new Error("error returned from database: (code: 5) database is locked"),
      )
      .mockResolvedValue({} as any);
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* () {
      yield { type: "text-delta", text: "Generated summary" } as any;
    });
    TASK_CONFIGS.enhance.onSuccess = vi.fn(async () => {});

    const taskId = "session-locked-read-enhance" as const;
    const promise = store.getState().generate(taskId, {
      model: {} as any,
      taskType: "enhance",
      args: { sessionId: "session-1", enhancedNoteId: "note-1" },
    });

    await vi.runAllTimersAsync();
    await promise;

    expect(TASK_CONFIGS.enhance.transformArgs).toHaveBeenCalledTimes(2);
    expect(TASK_CONFIGS.enhance.executeWorkflow).toHaveBeenCalledOnce();
    expect(store.getState().tasks[taskId]).toMatchObject({
      status: "success",
      streamedText: "Generated summary",
    });
  });

  it("retries summary persistence without generating it twice", async () => {
    vi.useFakeTimers();
    const store = createAITaskStore();

    TASK_CONFIGS.enhance.transformArgs = vi.fn(async () => ({}) as any);
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* () {
      yield { type: "text-delta", text: "Generated summary" } as any;
    });
    TASK_CONFIGS.enhance.onSuccess = vi
      .fn()
      .mockRejectedValueOnce(new Error("database table is locked"))
      .mockResolvedValue(undefined);

    const taskId = "session-locked-write-enhance" as const;
    const promise = store.getState().generate(taskId, {
      model: {} as any,
      taskType: "enhance",
      args: { sessionId: "session-1", enhancedNoteId: "note-1" },
    });

    await vi.runAllTimersAsync();
    await promise;

    expect(TASK_CONFIGS.enhance.executeWorkflow).toHaveBeenCalledOnce();
    expect(TASK_CONFIGS.enhance.onSuccess).toHaveBeenCalledTimes(2);
    expect(store.getState().tasks[taskId]).toMatchObject({
      status: "success",
      streamedText: "Generated summary",
    });
  });

  it("fails instead of saving a partial summary when the stream stalls", async () => {
    vi.useFakeTimers();
    const store = createAITaskStore();

    TASK_CONFIGS.enhance.transformArgs = vi.fn(async () => ({}) as any);
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* () {
      yield { type: "text-delta", text: "Generated summary" } as any;
      await new Promise(() => {});
    });
    TASK_CONFIGS.enhance.onSuccess = vi.fn(async () => {});

    const taskId = "session-idle-enhance" as const;
    const promise = store.getState().generate(taskId, {
      model: { provider: "openrouter" } as any,
      taskType: "enhance",
      args: { sessionId: "session-1", enhancedNoteId: "note-1" },
    });

    await vi.waitFor(() => {
      expect(store.getState().tasks[taskId]?.streamedText).toBe(
        "Generated summary",
      );
    });
    await vi.advanceTimersByTimeAsync(30_000);
    await promise;

    expect(TASK_CONFIGS.enhance.onSuccess).not.toHaveBeenCalled();
    expect(store.getState().tasks[taskId]?.status).toBe("error");
    expect(getAIErrorSource(store.getState().tasks[taskId]?.error)).toEqual({
      kind: "upstream",
    });
  });

  it("does not persist streamed text after cancellation during the idle timeout", async () => {
    vi.useFakeTimers();
    const store = createAITaskStore();

    TASK_CONFIGS.enhance.transformArgs = vi.fn(async () => ({}) as any);
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* () {
      yield { type: "text-delta", text: "Generated summary" } as any;
      await new Promise(() => {});
    });
    TASK_CONFIGS.enhance.onSuccess = vi.fn(async () => {});

    const taskId = "session-cancelled-enhance" as const;
    const promise = store.getState().generate(taskId, {
      model: {} as any,
      taskType: "enhance",
      args: { sessionId: "session-1", enhancedNoteId: "note-1" },
    });

    await vi.waitFor(() => {
      expect(store.getState().tasks[taskId]?.streamedText).toBe(
        "Generated summary",
      );
    });
    store.getState().cancel(taskId);
    await vi.advanceTimersByTimeAsync(30_000);
    await promise;

    expect(TASK_CONFIGS.enhance.onSuccess).not.toHaveBeenCalled();
    expect(store.getState().tasks[taskId]).toMatchObject({ status: "idle" });
  });

  it("fails a task when the provider never returns text", async () => {
    vi.useFakeTimers();
    const store = createAITaskStore();

    TASK_CONFIGS.enhance.transformArgs = vi.fn(async () => ({}) as any);
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* () {
      await new Promise(() => {});
    });
    TASK_CONFIGS.enhance.onSuccess = vi.fn(async () => {});

    const taskId = "session-start-timeout-enhance" as const;
    const promise = store.getState().generate(taskId, {
      model: {} as any,
      taskType: "enhance",
      args: { sessionId: "session-1", enhancedNoteId: "note-1" },
    });

    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(60_000);
    await promise;

    expect(TASK_CONFIGS.enhance.onSuccess).not.toHaveBeenCalled();
    expect(store.getState().tasks[taskId]).toMatchObject({
      status: "error",
      error: expect.objectContaining({
        message: "AI generation did not return any text.",
      }),
    });
  });

  it("stops generation before retaining an oversized output", async () => {
    const store = createAITaskStore();

    TASK_CONFIGS.enhance.transformArgs = vi.fn(async () => ({}) as any);
    TASK_CONFIGS.enhance.transforms = [];
    TASK_CONFIGS.enhance.executeWorkflow = vi.fn(async function* () {
      yield {
        type: "text-delta",
        text: "x".repeat(MAX_AI_TASK_STREAM_CHARACTERS + 1),
      } as any;
    });
    TASK_CONFIGS.enhance.onSuccess = vi.fn(async () => {});

    const taskId = "oversized-enhance" as const;
    await store.getState().generate(taskId, {
      model: {} as any,
      taskType: "enhance",
      args: { sessionId: "session-1", enhancedNoteId: "note-1" },
    });

    expect(TASK_CONFIGS.enhance.onSuccess).not.toHaveBeenCalled();
    expect(store.getState().tasks[taskId]).toMatchObject({
      status: "error",
      streamedText: "",
      error: expect.objectContaining({
        message: "AI generation exceeded the safe output limit.",
      }),
    });
  });
});

describe("coreModel", () => {
  it.each([
    ["ollama.chat", true],
    // Loading a built-in model and prefilling a meeting takes minutes.
    ["builtin.chat", true],
    ["openai.chat", false],
  ])("tells whether %s may start slowly", (provider, slowStart) => {
    expect(coreModel({ provider } as any)).toMatchObject({ slowStart });
  });
});

describe("extractUnderlyingError", () => {
  it("normalizes exhausted provider overload retries", () => {
    const retryError = new Error(
      "Failed after 3 attempts. Last error: Overloaded",
    );
    retryError.name = "AI_RetryError";
    (retryError as any).lastError = new Error("Overloaded");

    expect(extractUnderlyingError(retryError).message).toBe(
      "The AI model is overloaded right now. Wait a moment, then retry.",
    );
  });

  it("normalizes retryable API call failures", () => {
    const error = new APICallError({
      message: "Service unavailable",
      url: "https://example.com",
      requestBodyValues: {},
      statusCode: 503,
    });

    expect(extractUnderlyingError(error).message).toBe(
      "The AI model is overloaded right now. Wait a moment, then retry.",
    );
  });

  it("preserves API conflict errors", () => {
    const error = new APICallError({
      message: "Conflict",
      url: "https://example.com",
      requestBodyValues: {},
      statusCode: 409,
    });

    expect(extractUnderlyingError(error)).toBe(error);
  });

  it("keeps the message of mid-stream provider error payloads", () => {
    const error = extractUnderlyingError(
      {
        code: 400,
        message: "prompt is too long",
        metadata: { provider_name: "Anthropic" },
      },
      "openrouter",
    );

    expect(error.message).toBe("prompt is too long");
    expect(getAIErrorSource(error)).toEqual({
      kind: "provider",
      provider: "Anthropic",
    });
  });

  it("preserves non-transient errors", () => {
    const error = new Error("Invalid API key");

    expect(extractUnderlyingError(error)).toBe(error);
  });
});

describe("isRetryableAIError", () => {
  it("classifies API call errors that lost their prototype by shape", () => {
    const error = new Error(
      `Bad Request ${"transcript mentioning a timeout ".repeat(100)}`,
    );
    error.name = "AI_APICallError";
    (error as any).isRetryable = false;
    (error as any).statusCode = 400;

    expect(isRetryableAIError(error)).toBe(false);
  });

  it("keeps retryable shape-matched API call errors retryable", () => {
    const error = new Error("Overloaded");
    error.name = "AI_APICallError";
    (error as any).isRetryable = false;
    (error as any).statusCode = 529;

    expect(isRetryableAIError(error)).toBe(true);
  });

  it("does not pattern-match transient words inside long messages", () => {
    const error = new Error(
      `Invalid prompt: ${"the deploy timed out around 429 requests ".repeat(50)}`,
    );

    expect(isRetryableAIError(error)).toBe(false);
  });

  it("pattern-matches transient words in concise messages", () => {
    expect(isRetryableAIError(new Error("Request timed out"))).toBe(true);
  });
});
