import type {
  AiTaskEffect,
  AiTaskEvent,
  AiTaskModel,
  AiTaskStatus,
  AiTaskStep,
} from "@anlg/plugin-local-api";

type Task = {
  id: string;
  run: number;
  status: AiTaskStatus;
  model: AiTaskModel;
  fallback: AiTaskModel | null;
  step: AiTaskStep;
  locked: number;
};

const MAX_TASKS = 256;
const LOCK_DELAYS_MS = [250, 500, 1_000, 2_000, 4_000, 8_000, 16_000, 30_000];
const NEXT_STEP = {
  readSettings: "prepare",
  prepare: "generate",
  generate: "save",
} as const;

/**
 * A stand-in for the Rust core in tests that run without it. It is only as
 * good as its agreement with `crates/ai-task-runtime`, which `tasks.test.ts`
 * checks against the vectors that crate's tests write.
 */
export class TestAITaskCore {
  private tasks: Task[] = [];
  private effects: AiTaskEffect[] = [];

  /** The commands of `@anlg/plugin-local-api` the store drives it with. */
  static commands() {
    let core = new TestAITaskCore();
    let executor = 0;
    return {
      attachAiTasks: async () => {
        core = new TestAITaskCore();
        return { status: "ok" as const, data: ++executor };
      },
      dispatchAiTasks: async (from: number, events: AiTaskEvent[]) => ({
        status: "ok" as const,
        data:
          from === executor
            ? events.flatMap((event) => core.reduce(event))
            : null,
      }),
    };
  }

  reduce(event: AiTaskEvent): AiTaskEffect[] {
    this.effects = [];
    switch (event.type) {
      case "start":
        this.start(event);
        break;
      case "cancel":
      case "reset": {
        const task = this.tasks.find(({ id }) => id === event.task);
        if (!task) break;
        const wasRunning = task.status === "generating";
        this.show(task, "idle", event.type === "reset");
        if (wasRunning) this.end(task.run, false);
        break;
      }
      case "stepDone":
      case "stepFailed": {
        const task = this.tasks.find(
          ({ run, status, step }) =>
            run === event.run && status === "generating" && step === event.step,
        );
        if (!task) break;
        if (event.type === "stepDone") this.done(task);
        else this.failed(task, event.failure);
      }
    }
    return this.effects;
  }

  private start({
    task: id,
    run,
    model,
    fallback,
  }: Extract<AiTaskEvent, { type: "start" }>) {
    const existing = this.tasks.find((task) => task.id === id);
    if (existing?.status === "generating") return this.end(run, false);
    this.tasks = this.tasks.filter((task) => task !== existing);
    const isSame =
      fallback?.provider === model.provider && fallback.id === model.id;
    const task: Task = {
      id,
      run,
      status: "generating",
      model,
      fallback: isSame ? null : fallback,
      step: "readSettings",
      locked: 0,
    };
    this.show(task, "generating", true);
    this.take(task, "readSettings");
    while (this.tasks.length >= MAX_TASKS) {
      const index = this.tasks.findIndex(
        ({ status }) => status !== "generating",
      );
      const [oldest] = this.tasks.splice(Math.max(index, 0), 1);
      if (oldest.status === "generating") this.end(oldest.run, false);
      this.effects.push({ type: "forget", task: oldest.id });
    }
    this.tasks.push(task);
  }

  private done(task: Task) {
    if (task.step !== "save") return this.take(task, NEXT_STEP[task.step]);
    this.show(task, "success", false);
    this.end(task.run, true);
  }

  private failed(
    task: Task,
    failure: Extract<AiTaskEvent, { type: "stepFailed" }>["failure"],
  ) {
    const { run, step, fallback } = task;
    if (step === "generate" && fallback) {
      task.model = fallback;
      task.fallback = null;
      this.effects.push({ type: "fallBack", run });
      this.show(task, "generating", true);
      return this.take(task, "prepare");
    }
    const afterMs = LOCK_DELAYS_MS[task.locked];
    if (
      step !== "generate" &&
      failure === "databaseLocked" &&
      afterMs !== undefined
    ) {
      task.locked += 1;
      this.effects.push({ type: "step", run, step, afterMs });
      return;
    }
    this.show(task, failure === "aborted" ? "idle" : "error", true);
    this.end(run, false);
  }

  private take(task: Task, step: AiTaskStep) {
    task.step = step;
    task.locked = 0;
    this.effects.push(
      step === "generate"
        ? {
            type: "generate",
            run: task.run,
            startTimeoutMs: task.model.slowStart ? 300_000 : 60_000,
            idleTimeoutMs: 30_000,
          }
        : { type: "step", run: task.run, step, afterMs: 0 },
    );
  }

  private show(task: Task, status: AiTaskStatus, clearText: boolean) {
    task.status = status;
    const { id, run } = task;
    this.effects.push({ type: "show", task: id, run, status, clearText });
  }

  private end(run: number, completed: boolean) {
    this.effects.push({ type: "end", run, completed });
  }
}
