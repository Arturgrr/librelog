import { t } from "@lingui/core/macro";
import type { LanguageModel } from "ai";

import {
  type AiTaskEffect,
  type AiTaskEvent,
  type AiTaskFailure,
  type AiTaskModel,
  type AiTaskStep,
  commands as localApiCommands,
} from "@anlg/plugin-local-api";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  getModelProviderId,
  streamStallSource,
  withAIErrorSource,
} from "./shared/error-source";
import { applyTransforms } from "./shared/transform_infra";
import {
  TASK_CONFIGS,
  type TaskArgsMap,
  type TaskArgsMapTransformed,
  type TaskConfig,
  type TaskId,
  type TaskType,
} from "./task-configs";
import {
  AITaskInterruptedError,
  extractUnderlyingError,
  getTaskState,
  isLocalModelProviderId,
  MAX_AI_TASK_STREAM_CHARACTERS,
  type TaskFallbackModel,
  type TaskRunConfig,
  type TasksActions,
  type TaskState,
  type TaskStepInfo,
} from "./tasks";

import { isDatabaseLockError } from "~/db/retry";
import { displayLlmModelId } from "~/settings/ai/shared/model-display";
import { getStoredSettingValues } from "~/settings/queries";
import type { SettingValues } from "~/settings/schema";

type Tasks = Record<string, TaskState>;

type Run = {
  number: number;
  task: string;
  config: TaskRunConfig;
  model: LanguageModel;
  usedFallback: TaskFallbackModel["llm"] | null;
  settings: SettingValues;
  args: TaskArgsMapTransformed[TaskType] | null;
  text: string;
  error: Error | undefined;
  abort: AbortController;
  /** Whether the core that holds the tasks now has its start. */
  accepted: boolean;
  settle: () => void;
};

/** How often in a row to take the tasks back before giving up. */
const MAX_REATTACHES = 3;
const STREAM_TIMEOUT = Symbol("stream-timeout");

/**
 * Carries out what the AI task core (`crates/ai-task-runtime`) decides: reads
 * the settings and notes, calls the model and saves its text. Which tasks are
 * being written, what comes next for each, and when a step is tried again or
 * given up is the core's alone. The models, texts and errors stay here.
 */
export class AITaskExecutor {
  private runs = new Map<number, Run>();
  private lastRun = 0;
  private events: AiTaskEvent[] = [];
  private sending: Promise<void> | null = null;
  /** This window's number in the core; null until it first asks for a task. */
  private executor: number | null = null;

  constructor(
    private readonly store: {
      tasks: () => Tasks;
      setTasks: (tasks: Tasks) => void;
      generate: TasksActions["generate"];
    },
  ) {}

  /** Resolves once the run has ended, however it did. */
  start<T extends TaskType>(
    task: TaskId<T>,
    config: TaskRunConfig<T>,
  ): Promise<void> {
    const run = ++this.lastRun;
    const { [task]: _, ...others } = this.store.tasks();
    this.store.setTasks({
      ...others,
      [task]: {
        taskType: config.taskType,
        status: "generating",
        streamedText: "",
      },
    });
    return new Promise((settle) => {
      this.runs.set(run, {
        number: run,
        task,
        config: config as unknown as TaskRunConfig,
        model: config.model,
        usedFallback: null,
        settings: {},
        args: null,
        text: "",
        error: undefined,
        abort: new AbortController(),
        accepted: false,
        settle,
      });
      this.send({
        type: "start",
        task,
        run,
        model: coreModel(config.model),
        fallback: config.fallback ? coreModel(config.fallback.model) : null,
      });
    });
  }

  stop(type: "cancel" | "reset", task: string) {
    if (!this.store.tasks()[task]) return;
    // A window that only shows another's tasks has none in the core.
    if (this.lastRun > 0) this.send({ type, task });
    for (const run of this.runs.values()) {
      if (run.task === task) run.abort.abort();
    }
    this.show(task, "idle", type === "reset");
  }

  private send(event: AiTaskEvent) {
    this.events.push(event);
    this.flush();
  }

  // One call at a time, so events reach the core in the order they happened;
  // what happens during a call goes together in the next one.
  private flush() {
    this.sending ??= this.sendAll().finally(() => {
      this.sending = null;
      if (this.events.length > 0) this.flush();
    });
  }

  private async sendAll() {
    let refusals = 0;
    try {
      while (this.events.length > 0) {
        if (this.executor === null) {
          const attached = await localApiCommands.attachAiTasks();
          if (attached.status === "error") throw new Error(attached.error);
          this.executor = attached.data;
        }
        const events = this.events.splice(0);
        const result = await localApiCommands.dispatchAiTasks(
          this.executor,
          events,
        );
        if (result.status === "error") throw new Error(result.error);
        if (result.data === null) {
          // Another executor attached, and the core forgot the runs under way.
          // It ignores what is left of them when all is sent again.
          const interrupted = new AITaskInterruptedError(
            t`AI generation was interrupted. Try again.`,
          );
          if (++refusals > MAX_REATTACHES) throw interrupted;
          this.executor = null;
          this.events.unshift(...events);
          this.interrupt(
            [...this.runs.values()].filter((run) => run.accepted),
            interrupted,
          );
          continue;
        }
        refusals = 0;
        for (const event of events) {
          if (event.type !== "start") continue;
          const run = this.runs.get(event.run);
          if (run) run.accepted = true;
        }
        const effects = result.data;
        effects.forEach((effect, index) => {
          const later = effects.slice(index + 1);
          try {
            this.carryOut(effect, later);
          } catch (error) {
            this.abandon(effect, later, error);
          }
        });
      }
    } catch (error) {
      this.lose(error);
    }
  }

  /** Ends every run here, since the core will not say how it ended. */
  private lose(error: unknown) {
    console.error("[ai-task] core unreachable", error);
    this.executor = null;
    this.events = [];
    this.interrupt([...this.runs.values()], error);
  }

  /** Ends the one run whose effect failed, here and in the core. */
  private abandon(effect: AiTaskEffect, later: AiTaskEffect[], error: unknown) {
    console.error(`[ai-task] could not carry out "${effect.type}"`, error);
    const run = "run" in effect ? this.runs.get(effect.run) : undefined;
    // The core has ended it already, and how it ended comes next.
    if (
      !run ||
      later.some((next) => next.type === "end" && next.run === run.number)
    )
      return;
    this.interrupt([run], error);
    this.send({ type: "cancel", task: run.task });
  }

  private interrupt(runs: Run[], cause: unknown) {
    const error =
      cause instanceof AITaskInterruptedError
        ? cause
        : new AITaskInterruptedError(extractUnderlyingError(cause).message);
    for (const run of runs) {
      this.runs.delete(run.number);
      const wasStopped = run.abort.signal.aborted;
      run.abort.abort();
      try {
        if (!wasStopped) this.show(run.task, "error", true, error);
      } catch (error) {
        console.error("[ai-task] could not show the failure", error);
      }
      run.settle();
    }
  }

  private carryOut(effect: AiTaskEffect, later: AiTaskEffect[]) {
    switch (effect.type) {
      case "show":
        // Ended here first, which already shows.
        if (!this.runs.has(effect.run)) return;
        if (this.isOutdated(effect.task, later)) return;
        return this.show(
          effect.task,
          effect.status,
          effect.clearText,
          effect.status === "error"
            ? this.runs.get(effect.run)?.error
            : undefined,
        );
      case "forget": {
        if (this.isOutdated(effect.task, later)) return;
        const { [effect.task]: _, ...others } = this.store.tasks();
        return this.store.setTasks(others);
      }
      case "step":
        return void this.step(effect.run, effect.step, effect.afterMs, (run) =>
          this.perform(run, effect.step),
        );
      case "generate":
        return void this.step(effect.run, "generate", 0, (run) =>
          this.write(run, effect),
        );
      case "fallBack":
        return this.fallBack(this.runs.get(effect.run));
      case "end":
        return this.end(effect);
    }
  }

  // What was asked for since already shows, and has its own answer.
  private isOutdated(task: string, later: AiTaskEffect[]) {
    return (
      later.some((effect) => effect.type === "show" && effect.task === task) ||
      this.events.some((event) => "task" in event && event.task === task)
    );
  }

  private end({ run: number, completed }: { run: number; completed: boolean }) {
    const run = this.runs.get(number);
    if (!run) return;
    this.runs.delete(number);
    if (completed) {
      try {
        run.config.onComplete?.(run.text);
      } catch (error) {
        console.error("Task onComplete callback failed:", error);
      }
    } else {
      run.abort.abort();
    }
    run.settle();
  }

  private async step(
    number: number,
    step: AiTaskStep,
    afterMs: number,
    work: (run: Run) => Promise<void>,
  ) {
    const run = this.runs.get(number);
    if (!run) return;
    const { signal } = run.abort;
    let failure: AiTaskFailure | null = null;
    try {
      if (afterMs > 0) {
        await new Promise((resolve) => setTimeout(resolve, afterMs));
      }
      if (signal.aborted) return;
      await work(run);
    } catch (error) {
      failure = failureOf(error);
      run.error = extractUnderlyingError(error, getModelProviderId(run.model));
    }
    // Stopped: the core has been told, and waits for no answer.
    if (signal.aborted) return;
    this.send(
      failure
        ? { type: "stepFailed", run: number, step, failure }
        : { type: "stepDone", run: number, step },
    );
  }

  private async perform(run: Run, step: AiTaskStep) {
    const { config, usedFallback } = run;
    const taskConfig = configOf(run);
    switch (step) {
      case "readSettings":
        run.settings = (await getStoredSettingValues()).values;
        return;
      case "prepare":
        run.args = await taskConfig.transformArgs(
          usedFallback && config.taskType === "enhance"
            ? ({
                ...config.args,
                llm: usedFallback,
              } as TaskArgsMap[TaskType])
            : config.args,
          run.settings,
        );
        return;
      case "save":
        await taskConfig.onSuccess?.({
          taskId: run.task as TaskId,
          text: run.text,
          model: run.model,
          fallback: usedFallback,
          args: config.args,
          transformedArgs: run.args!,
          signal: run.abort.signal,
          startTask: (nextTaskId, nextConfig) =>
            this.store.generate(nextTaskId, {
              fallback: usedFallback ? null : config.fallback,
              ...nextConfig,
            }),
          getTaskState: (nextTaskId) =>
            getTaskState(this.store.tasks(), nextTaskId),
        });
    }
  }

  private fallBack(run: Run | undefined) {
    const fallback = run?.config.fallback;
    if (!run || !fallback) return;
    run.model = fallback.model;
    run.usedFallback = fallback.llm;
    if (run.abort.signal.aborted) return;
    console.warn("[ai-task] trying the fallback model", run.error);
    const failedLabel = displayLlmModelId(languageModelId(run.config.model));
    const fallbackLabel = displayLlmModelId(fallback.llm.model);
    toast.warning(t`Trying your fallback model`, {
      id: `llm-fallback-${run.task}`,
      description:
        run.config.taskType === "title"
          ? t`${failedLabel} could not write the title. Trying ${fallbackLabel} instead.`
          : t`${failedLabel} could not write the summary. Trying ${fallbackLabel} instead.`,
    });
  }

  private async write(
    run: Run,
    limits: { startTimeoutMs: number; idleTimeoutMs: number },
  ) {
    const { model, abort } = run;
    const taskConfig = configOf(run);
    let fullText = "";
    let reasoningActive = false;
    const onProgress = (currentStep: TaskStepInfo) =>
      this.update(run, { currentStep });

    const workflowAbortController = new AbortController();
    const abortWorkflow = () => workflowAbortController.abort();
    abort.signal.addEventListener("abort", abortWorkflow, { once: true });
    let workflowCompleted = false;

    try {
      const iterator = applyTransforms(
        taskConfig.executeWorkflow({
          model,
          args: run.args!,
          onProgress,
          signal: workflowAbortController.signal,
        }),
        taskConfig.transforms ?? [],
        { stopStream: abortWorkflow },
      )[Symbol.asyncIterator]();

      while (true) {
        const result = await readWithTimeout(
          iterator,
          fullText.trim() ? limits.idleTimeoutMs : limits.startTimeoutMs,
        );
        abort.signal.throwIfAborted();

        if (result === STREAM_TIMEOUT) {
          throw withAIErrorSource(
            new Error(
              fullText.trim()
                ? t`The AI model stopped responding before it finished.`
                : t`AI generation did not return any text.`,
            ),
            streamStallSource(getModelProviderId(model)),
          );
        }

        if (result.done) {
          workflowCompleted = true;
          break;
        }

        const chunk = result.value;

        if (chunk.type === "error") {
          throw chunk.error;
        } else if (
          (chunk.type === "reasoning-start" ||
            chunk.type === "reasoning-delta") &&
          !reasoningActive &&
          !fullText
        ) {
          reasoningActive = true;
          onProgress({ type: "reasoning" });
        } else if (chunk.type === "text-delta") {
          if (reasoningActive) {
            reasoningActive = false;
            onProgress({ type: "generating" });
          }
          if (
            fullText.length + chunk.text.length >
            MAX_AI_TASK_STREAM_CHARACTERS
          ) {
            throw new Error(t`AI generation exceeded the safe output limit.`);
          }
          fullText += chunk.text;
          this.update(run, { streamedText: fullText });
        }
      }
    } finally {
      if (!workflowCompleted) {
        workflowAbortController.abort();
      }
      abort.signal.removeEventListener("abort", abortWorkflow);
    }
    run.text = fullText;
  }

  /** What `run` writes, unless the task is no longer its. */
  private update(
    run: Run,
    change: Pick<Partial<TaskState>, "streamedText" | "currentStep">,
  ) {
    const tasks = this.store.tasks();
    const task = tasks[run.task];
    if (!task || run.abort.signal.aborted) return;
    this.store.setTasks({ ...tasks, [run.task]: { ...task, ...change } });
  }

  private show(
    id: string,
    status: TaskState["status"],
    clearText: boolean,
    error?: Error,
  ) {
    const tasks = this.store.tasks();
    const task = tasks[id];
    if (!task) return;
    const streamedText = clearText ? "" : task.streamedText;
    if (
      task.status === status &&
      task.streamedText === streamedText &&
      task.error === error &&
      !task.currentStep
    ) {
      return;
    }
    this.store.setTasks({
      ...tasks,
      [id]: { taskType: task.taskType, status, streamedText, error },
    });
  }
}

function configOf(run: Run) {
  return TASK_CONFIGS[run.config.taskType] as TaskConfig;
}

function languageModelId(model: LanguageModel) {
  return typeof model === "string" ? model : model.modelId;
}

export function coreModel(model: LanguageModel): AiTaskModel {
  const provider = getModelProviderId(model);
  return {
    provider,
    id: languageModelId(model) ?? "",
    // Antigravity's tool sends nothing until the whole reply is ready.
    slowStart: isLocalModelProviderId(provider) || provider === "antigravity",
  };
}

function failureOf(error: unknown): AiTaskFailure {
  if (isDatabaseLockError(error)) return "databaseLocked";
  return error instanceof Error &&
    (error.name === "AbortError" || error.message === "Aborted")
    ? "aborted"
    : "other";
}

async function readWithTimeout<T>(
  iterator: AsyncIterator<T>,
  timeoutMs: number,
): Promise<IteratorResult<T> | typeof STREAM_TIMEOUT> {
  let timeoutId: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<typeof STREAM_TIMEOUT>((resolve) => {
    timeoutId = setTimeout(() => resolve(STREAM_TIMEOUT), timeoutMs);
  });

  try {
    return await Promise.race([iterator.next(), timeout]);
  } finally {
    clearTimeout(timeoutId);
  }
}
