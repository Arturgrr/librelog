import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { AutomationEffect, AutomationEvent } from "@anlg/plugin-local-api";

const mocks = vi.hoisted(() => ({
  attach: vi.fn(),
  dispatch: vi.fn(),
  nudge: undefined as (() => void) | undefined,
  sensitive: vi.fn(),
  values: {} as Record<string, unknown>,
}));

vi.mock("@anlg/plugin-local-api", () => ({
  commands: {
    attachAutomations: mocks.attach,
    dispatchAutomations: mocks.dispatch,
  },
  events: {
    automationsWaiting: {
      listen: async (listener: () => void) => {
        mocks.nudge = listener;
        return () => {
          mocks.nudge = undefined;
        };
      },
    },
  },
}));
vi.mock("~/db", () => ({ liveQueryClient: { execute: vi.fn() } }));
vi.mock("~/session/sensitive", () => ({
  loadSensitiveSessionIds: mocks.sensitive,
}));
vi.mock("~/note-types/queries", () => ({}));
vi.mock("~/session/content-queries", () => ({}));
vi.mock("~/session/queries/creation", () => ({}));
vi.mock("~/settings/queries", () => ({
  getStoredSettingValues: async () => ({ values: mocks.values }),
  setSettingValue: vi.fn(),
  setSettingValues: vi.fn(),
}));

import { startAutomationExecutor } from "./executor";

const check = (run: number): AutomationEffect => ({
  type: "checkSensitive",
  run,
  session: "s1",
});

/** What waits in the core for each executor; `null` once it is replaced. */
let outbox: AutomationEffect[] | null;
let told: { executor: number; events: AutomationEvent[] }[];
let stop: () => void;

beforeEach(() => {
  vi.useFakeTimers();
  outbox = [];
  told = [];
  let executor = 0;
  mocks.attach.mockReset().mockImplementation(async () => ({
    status: "ok",
    data: ++executor,
  }));
  mocks.dispatch.mockReset().mockImplementation(async (executor, events) => {
    told.push({ executor, events });
    return { status: "ok", data: outbox?.splice(0) ?? null };
  });
  mocks.sensitive.mockReset().mockResolvedValue(new Set(["s1"]));
  mocks.values = {};
});

afterEach(() => {
  stop();
  vi.useRealTimers();
});

const settle = (ms = 0) => vi.advanceTimersByTimeAsync(ms);

it("takes what waited before the window opened, and what it is told of later", async () => {
  outbox!.push(check(1));
  stop = startAutomationExecutor(() => null);
  await settle();
  outbox!.push(check(2));
  mocks.nudge!();
  await settle();

  expect(told.flatMap(({ events }) => events)).toEqual([
    { type: "modelReady", ready: false },
    { type: "sensitiveChecked", run: 1, sensitive: true },
    { type: "modelReady", ready: false },
    { type: "sensitiveChecked", run: 2, sensitive: true },
  ]);
});

it("tells the core why something failed instead of leaving it to wait", async () => {
  mocks.sensitive.mockRejectedValue(new Error("no database"));
  outbox!.push(check(1));
  stop = startAutomationExecutor(() => null);
  await settle();

  expect(told[1].events[1]).toEqual({
    type: "failed",
    run: 1,
    message: "no database",
  });
});

it("attaches again when an answer could not be told, as the core would wait for it forever", async () => {
  stop = startAutomationExecutor(() => null);
  await settle();
  mocks.dispatch.mockRejectedValueOnce(new Error("ipc"));
  mocks.nudge!();
  await settle(1000);

  expect(mocks.attach).toHaveBeenCalledTimes(2);
  expect(told[told.length - 1].executor).toBe(2);
});

it("leaves the automations to the window that replaced it", async () => {
  stop = startAutomationExecutor(() => null);
  await settle();
  outbox = null;
  mocks.nudge!();
  await settle(10_000);
  mocks.nudge!();
  await settle(10_000);

  expect(told).toHaveLength(2);
  expect(mocks.attach).toHaveBeenCalledTimes(1);
});

it("offers only scheduled workflows that are on and ready, with how the updates stand", async () => {
  const digest = { id: "d", type: "meeting_digest", period: "day" };
  const workflow = (id: string, over: object = {}) => ({
    id,
    enabled: true,
    trigger: "schedule",
    schedule: { frequency: "daily", weekday: 0, time: "08:00" },
    steps: [digest],
    ...over,
  });
  mocks.values = {
    automation_workflows_extended: JSON.stringify({
      order: [],
      workflows: [
        workflow("on", {
          lastRun: { at: "2026-12-21T08:00:00Z", status: "error", detail: "" },
        }),
        workflow("off", { enabled: false }),
        workflow("empty", { steps: [] }),
        workflow("other", { trigger: "speakers_named" }),
      ],
    }),
    agent_profile_auto_update: true,
    knowledge_base_updated_at: "2026-12-20T08:00:00Z",
  };
  outbox!.push({ type: "readSchedule", run: 1 });
  stop = startAutomationExecutor(() => null);
  await settle();

  expect(told[1].events[1]).toEqual({
    type: "scheduleRead",
    run: 1,
    workflows: [
      {
        id: "on",
        conditional: false,
        schedule: { frequency: "daily", weekday: 0, time: "08:00" },
        steps: [{ id: "d", exports: false }],
        lastRunAt: "2026-12-21T08:00:00Z",
        processed: false,
      },
    ],
    profile: { enabled: true, updatedAt: "" },
    knowledge: { enabled: false, updatedAt: "2026-12-20T08:00:00Z" },
  });
});
