import { APICallError, type LanguageModel } from "ai";
import type { StoreApi } from "zustand";

import { AITaskExecutor } from "./executor";
import {
  type AIErrorSource,
  attributeAIError,
  withAIErrorSource,
} from "./shared/error-source";
import type { TaskArgsMap, TaskId, TaskType } from "./task-configs";

export type TasksState = {
  tasks: Record<string, TaskState>;
};

/** The model a failed summary or title is written with instead. */
export type TaskFallbackModel = {
  model: LanguageModel;
  llm: { provider: string; model: string };
};

export type TaskRunConfig<T extends TaskType = TaskType> = {
  model: LanguageModel;
  fallback?: TaskFallbackModel | null;
  taskType: T;
  args: TaskArgsMap[T];
  onComplete?: (text: string) => void;
};

export type TasksActions = {
  generate: <T extends TaskType>(
    taskId: TaskId<T>,
    config: TaskRunConfig<T>,
  ) => Promise<void>;
  cancel: (taskId: string) => void;
  reset: (taskId: string) => void;
  syncRemoteTasks: (tasks: Record<string, RemoteTaskState>) => void;
  getState: <T extends TaskType>(taskId: TaskId<T>) => TaskState<T> | undefined;
};

export type TaskStepInfo<T extends TaskType = TaskType> =
  | { type: "generating" }
  | { type: "reasoning" }
  | (T extends "enhance"
      ?
          | { type: "analyzing" }
          | { type: "retrying"; attempt: number; reason: string }
          | { type: "summarizing-part"; part: number; total: number }
          | { type: "combining-parts"; total: number }
      : never);

export type TaskStatus = "idle" | "generating" | "success" | "error";

export type TaskState<T extends TaskType = TaskType> = {
  taskType: T;
  status: TaskStatus;
  streamedText: string;
  error?: Error;
  currentStep?: TaskStepInfo<T>;
};

export type RemoteTaskState<T extends TaskType = TaskType> = {
  taskType: T;
  status: TaskStatus;
  streamedText: string;
  error?: { name?: string; message: string; source?: AIErrorSource };
  currentStep?: TaskStepInfo<T>;
};

export function getTaskState<T extends TaskType>(
  tasks: TasksState["tasks"],
  taskId: TaskId<T>,
): TaskState<T> | undefined {
  const state = tasks[taskId];
  if (state?.taskType) {
    return state as TaskState<T>;
  }
  return undefined;
}

const initialState: TasksState = {
  tasks: {},
};

/** The run was cut short here, whatever its model would have answered. */
export class AITaskInterruptedError extends Error {
  name = "AITaskInterruptedError";
}

const LOCAL_MODEL_PROVIDERS = new Set([
  "apple_foundation",
  "builtin",
  "lmstudio",
  "ollama",
  "unsloth",
]);

export function isLocalModelProviderId(providerId: string) {
  return LOCAL_MODEL_PROVIDERS.has(providerId);
}

export const MAX_RETAINED_AI_TASKS = 256;
export const MAX_AI_TASK_STREAM_CHARACTERS = 256 * 1024;

/**
 * Mirrors the tasks as the core (`crates/ai-task-runtime`) says they are,
 * with the text and errors that stay in this window. What this window asks for
 * shows at once, before the core has answered, since callers read it back.
 */
export const createTasksSlice = <T extends TasksState & TasksActions>(
  set: StoreApi<T>["setState"],
  get: StoreApi<T>["getState"],
): TasksState & TasksActions => {
  const executor = new AITaskExecutor({
    tasks: () => get().tasks,
    setTasks: (tasks) => set((state) => ({ ...state, tasks })),
    generate: (taskId, config) => get().generate(taskId, config),
  });

  return {
    ...initialState,
    getState: <Task extends TaskType>(
      taskId: TaskId<Task>,
    ): TaskState<Task> | undefined =>
      get().tasks[taskId] as TaskState<Task> | undefined,
    cancel: (taskId) => executor.stop("cancel", taskId),
    reset: (taskId) => executor.stop("reset", taskId),
    syncRemoteTasks: (tasks) => {
      set((state) => ({
        ...state,
        tasks: Object.fromEntries(
          Object.entries(tasks)
            .slice(-MAX_RETAINED_AI_TASKS)
            .map(([taskId, task]) => [taskId, toSyncedTaskState(task)]),
        ),
      }));
    },
    generate: async (taskId, config) => {
      // The core refuses it too, but only after it would have cleared the text.
      if (get().tasks[taskId]?.status === "generating") return;
      await executor.start(taskId, config);
    },
  };
};

function toSyncedTaskState(task: RemoteTaskState): TaskState {
  return {
    taskType: task.taskType,
    status: task.status,
    streamedText: task.streamedText.slice(0, MAX_AI_TASK_STREAM_CHARACTERS),
    error: task.error ? createSyncedTaskError(task.error) : undefined,
    currentStep: task.currentStep,
  };
}

function createSyncedTaskError(error: NonNullable<RemoteTaskState["error"]>) {
  const synced = new Error(error.message);
  if (error.name) {
    synced.name = error.name;
  }
  return withAIErrorSource(synced, error.source);
}

export function extractUnderlyingError(err: unknown, providerId = ""): Error {
  const underlying = findUnderlyingError(err);
  const error =
    underlying instanceof Error
      ? normalizeTaskError(underlying)
      : errorFromPayload(underlying);
  return withAIErrorSource(error, attributeAIError(underlying, providerId));
}

function errorFromPayload(value: unknown): Error {
  if (typeof value === "object" && value !== null) {
    const { message } = value as { message?: unknown };
    if (typeof message === "string" && message.trim()) {
      return normalizeTaskError(new Error(message));
    }
  }
  return new Error(String(value));
}

function findUnderlyingError(err: unknown): unknown {
  if (!(err instanceof Error)) {
    return err;
  }

  if (err.name === "AI_RetryError") {
    if ("cause" in err && err.cause instanceof Error) {
      return err.cause;
    }

    if ("lastError" in err && err.lastError instanceof Error) {
      return err.lastError;
    }

    if ("errors" in err && Array.isArray((err as any).errors)) {
      const errors = (err as any).errors;
      if (errors.length > 0 && errors[errors.length - 1] instanceof Error) {
        return errors[errors.length - 1];
      }
    }

    const match = err.message.match(/Last error: (.+)$/);
    if (match) {
      const underlyingMessage = match[1];
      const underlyingError = new Error(underlyingMessage);
      underlyingError.name = "AI_ProviderError";
      return underlyingError;
    }
  }

  return err;
}

const TRANSIENT_AI_ERROR_MESSAGE =
  "The AI model is overloaded right now. Wait a moment, then retry.";

const TRANSIENT_AI_ERROR_PATTERNS = [
  "overload",
  "rate limit",
  "rate_limit",
  "too many requests",
  "429",
  "timeout",
  "timed out",
  "temporarily unavailable",
  "service unavailable",
  "502",
  "503",
  "504",
];

function normalizeTaskError(error: Error): Error {
  if (!isRetryableAIError(error)) {
    return error;
  }

  const normalized = new Error(TRANSIENT_AI_ERROR_MESSAGE);
  normalized.name = error.name;
  return normalized;
}

const MAX_CLASSIFIABLE_MESSAGE_LENGTH = 1_000;

export function isRetryableAIError(error: Error): boolean {
  if (APICallError.isInstance(error) || isAPICallErrorShape(error)) {
    const apiError = error as Error & {
      statusCode?: number;
      isRetryable?: boolean;
    };
    if (apiError.statusCode === 409) {
      return false;
    }

    return (
      apiError.isRetryable === true ||
      apiError.statusCode === 429 ||
      apiError.statusCode === 408 ||
      (typeof apiError.statusCode === "number" && apiError.statusCode >= 500)
    );
  }

  // API call error messages embed the request body, so scanning long messages
  // would match transient-looking words inside user content and misclassify
  // permanent failures as retryable.
  if (error.message.length > MAX_CLASSIFIABLE_MESSAGE_LENGTH) {
    return false;
  }

  const message = error.message.toLowerCase();
  return TRANSIENT_AI_ERROR_PATTERNS.some((pattern) =>
    message.includes(pattern),
  );
}

// A duplicated `ai` package in the bundle defeats APICallError.isInstance, so
// also match the serialized shape.
function isAPICallErrorShape(error: Error): boolean {
  return (
    error.name === "AI_APICallError" &&
    typeof (error as { isRetryable?: unknown }).isRetryable === "boolean"
  );
}
