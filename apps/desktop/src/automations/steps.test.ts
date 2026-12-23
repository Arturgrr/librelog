import { beforeEach, describe, expect, it, vi } from "vitest";

import type { AutomationTrigger } from "@anlg/plugin-local-api";

import { DEFAULT_MARKDOWN_EXPORT_OPTIONS } from "./markdown-export";

const mocks = vi.hoisted(() => ({
  exportMeetingMarkdown: vi.fn(),
  getStoredSettingValues: vi.fn(),
  setSettingValue: vi.fn(),
  requestAutoEnhance: vi.fn(),
  loadFolderPaths: vi.fn(),
  updateSession: vi.fn(),
  sensitive: new Set<string>(),
}));

vi.mock("~/session/sensitive", () => ({
  loadSensitiveSessionIds: async () => mocks.sensitive,
}));

vi.mock("~/services/enhancer", () => ({
  getEnhancerService: () => ({ requestAutoEnhance: mocks.requestAutoEnhance }),
}));

vi.mock("~/session/queries/folders", () => ({
  loadFolderPaths: mocks.loadFolderPaths,
}));

vi.mock("~/session/queries/sessions", () => ({
  updateSession: mocks.updateSession,
}));

vi.mock("@anlg/plugin-local-api", () => ({
  commands: {
    exportMeetingMarkdown: mocks.exportMeetingMarkdown,
  },
}));

vi.mock("~/settings/queries", () => ({
  getStoredSettingValues: mocks.getStoredSettingValues,
  setSettingValue: mocks.setSettingValue,
  setSettingValues: async (values: Record<string, unknown>) => {
    for (const [key, value] of Object.entries(values)) {
      await mocks.setSettingValue(key, value);
    }
  },
}));

import {
  automationPlan,
  readTriggeredWorkflows,
  runStarterExport,
  runWorkflowStep,
  saveProcessedSession,
} from "./steps";
import { parseAutomationRunRecord } from "./types";
import { readAutomationWorkflows } from "./workflows";

function storedSettings(values: Record<string, unknown>) {
  mocks.getStoredSettingValues.mockResolvedValue({
    values,
    hasValues: new Set(Object.keys(values)),
  });
}

function recordedRun(settingKey: string) {
  const calls = mocks.setSettingValue.mock.calls.filter(
    (entry) => entry[0] === settingKey,
  );
  const call = calls[calls.length - 1];
  return call ? parseAutomationRunRecord(call[1] as string) : null;
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.sensitive.clear();
  mocks.setSettingValue.mockResolvedValue(undefined);
});

describe("the Markdown export starter", () => {
  it("does nothing while the automation is disabled", async () => {
    storedSettings({
      automation_markdown_export_enabled: false,
      automation_markdown_export_directory: "/exports",
    });

    await runStarterExport("session-1");

    expect(mocks.exportMeetingMarkdown).not.toHaveBeenCalled();
    expect(mocks.setSettingValue).not.toHaveBeenCalled();
  });

  it("exports the meeting and records a successful run", async () => {
    storedSettings({
      automation_markdown_export_enabled: true,
      automation_markdown_export_directory: "/exports",
    });
    mocks.exportMeetingMarkdown.mockResolvedValue({
      status: "ok",
      data: { path: "/exports/2026-08-07 Standup [abc123].md", sha256: "hash" },
    });

    await runStarterExport("session-1");

    expect(mocks.exportMeetingMarkdown).toHaveBeenCalledWith(
      "session-1",
      "/exports",
      null,
      null,
    );
    expect(recordedRun("automation_markdown_export_last_run")).toMatchObject({
      status: "success",
      detail: "/exports/2026-08-07 Standup [abc123].md",
    });
  });

  it("never exports a sensitive meeting", async () => {
    mocks.sensitive.add("session-1");
    storedSettings({
      automation_markdown_export_enabled: true,
      automation_markdown_export_directory: "/exports",
    });

    await runStarterExport("session-1");

    expect(mocks.exportMeetingMarkdown).not.toHaveBeenCalled();
    expect(mocks.setSettingValue).not.toHaveBeenCalled();
  });

  it("records a failed run when the export command errors", async () => {
    storedSettings({
      automation_markdown_export_enabled: true,
      automation_markdown_export_directory: "/exports",
    });
    mocks.exportMeetingMarkdown.mockResolvedValue({
      status: "error",
      error: "could not write markdown export: denied",
    });

    await runStarterExport("session-1");

    expect(recordedRun("automation_markdown_export_last_run")).toMatchObject({
      status: "error",
      detail: "could not write markdown export: denied",
    });
  });
});

describe("parsers", () => {
  it("round-trips run records and rejects malformed values", () => {
    const record = {
      at: "2026-08-07T12:00:00.000Z",
      status: "success",
      detail: "/exports/file.md",
    };
    expect(parseAutomationRunRecord(JSON.stringify(record))).toEqual(record);
    expect(parseAutomationRunRecord(undefined)).toBeNull();
    expect(parseAutomationRunRecord("{broken")).toBeNull();
    expect(parseAutomationRunRecord('{"status":"success"}')).toBeNull();
  });
});

/** Runs every step of `trigger`'s workflows on session-1, as the core would. */
async function runSteps(trigger: AutomationTrigger) {
  const details: string[] = [];
  for (const workflow of await readTriggeredWorkflows(trigger)) {
    for (const { id } of automationPlan(workflow, "session-1").steps) {
      const step = workflow.steps.find((entry) => entry.id === id)!;
      details.push(await runWorkflowStep("session-1", workflow, step));
    }
  }
  return details;
}

const exportStep = {
  id: "step",
  type: "markdown_export",
  directory: "/exports",
};

function storedWorkflow(over: Record<string, unknown>) {
  storedSettings({
    automation_workflows: JSON.stringify([
      { id: "wf", enabled: true, trigger: "note_enhanced", ...over },
    ]),
  });
}

describe("the workflows a note sets off", () => {
  it("leaves out those that are off, for something else, or with nothing to run", async () => {
    const workflow = (id: string, over: object) => ({
      id,
      enabled: true,
      trigger: "meeting_completed",
      steps: [exportStep],
      ...over,
    });
    storedSettings({
      automation_workflows: JSON.stringify([
        workflow("off", { enabled: false }),
        workflow("other", { trigger: "note_enhanced" }),
        workflow("template", {
          steps: [{ id: "t", type: "summary_template", templateId: "x" }],
        }),
        workflow("mine", { processedSessionIds: ["session-1"] }),
      ]),
    });

    const plans = (await readTriggeredWorkflows("meeting_completed")).map(
      (entry) => automationPlan(entry, "session-1"),
    );

    expect(plans).toMatchObject([
      {
        id: "mine",
        conditional: false,
        steps: [{ id: "step", exports: true }],
        processed: true,
      },
    ]);
  });

  // It would set itself off again.
  it.each(["note_enhanced", "meeting_completed"] as const)(
    "never regenerates the summary from a %s workflow",
    async (trigger) => {
      storedWorkflow({
        trigger,
        steps: [{ id: "regen", type: "regenerate_summary" }, exportStep],
      });

      const [workflow] = await readTriggeredWorkflows(trigger);

      expect(automationPlan(workflow).steps).toEqual([
        { id: "step", exports: true },
      ]);
    },
  );

  it("keeps the last 50 notes a workflow ran for, without repeats", async () => {
    const values: Record<string, unknown> = {
      automation_workflows: JSON.stringify([
        {
          id: "wf",
          enabled: true,
          trigger: "meeting_completed",
          steps: [exportStep],
          processedSessionIds: Array.from({ length: 50 }, (_, i) => `s${i}`),
        },
      ]),
    };
    storedSettings(values);
    mocks.setSettingValue.mockImplementation(async (key: string, value) => {
      values[key] = value;
    });

    await saveProcessedSession("wf", "s7");
    await saveProcessedSession("wf", "new");

    const [saved] = readAutomationWorkflows(values);
    expect(saved.processedSessionIds).toHaveLength(50);
    expect(saved.processedSessionIds[0]).toBe("s1");
    expect(saved.processedSessionIds[49]).toBe("new");
  });
});

describe("workflow steps", () => {
  it("passes the selected options to the writer", async () => {
    const options = {
      ...DEFAULT_MARKDOWN_EXPORT_OPTIONS,
      include_memo: false,
      filename: "{title} recap",
      include_id_suffix: false,
    };
    storedWorkflow({
      steps: [{ ...exportStep, directory: " /exports ", options }],
    });
    mocks.exportMeetingMarkdown.mockResolvedValue({
      status: "ok",
      data: { path: "/exports/Planning recap.md", sha256: "hash" },
    });

    expect(await runSteps("note_enhanced")).toEqual([
      "/exports/Planning recap.md",
    ]);
    expect(mocks.exportMeetingMarkdown).toHaveBeenCalledWith(
      "session-1",
      "/exports",
      options,
      null,
    );
  });

  it("asks the exporter to replace the file from the previous title", async () => {
    storedSettings({
      automation_workflows: JSON.stringify([
        {
          id: "wf",
          enabled: true,
          trigger: "note_enhanced",
          steps: [exportStep],
        },
      ]),
      automation_markdown_export_files: JSON.stringify([
        {
          key: "wf:step:session-1",
          path: "/exports/Planning.md",
          sha256: "old",
        },
      ]),
    });
    mocks.exportMeetingMarkdown.mockResolvedValue({
      status: "ok",
      data: { path: "/exports/Launch.md", sha256: "new" },
    });

    await runSteps("note_enhanced");

    expect(mocks.exportMeetingMarkdown).toHaveBeenCalledWith(
      "session-1",
      "/exports",
      null,
      { path: "/exports/Planning.md", sha256: "old", notes_sha256: null },
    );
    expect(
      JSON.parse(
        mocks.setSettingValue.mock.calls.find(
          (entry) => entry[0] === "automation_markdown_export_files",
        )?.[1] as string,
      ),
    ).toEqual([
      { key: "wf:step:session-1", path: "/exports/Launch.md", sha256: "new" },
    ]);
  });

  it("still writes the Markdown file when a stored workflow has a removed Slack step", async () => {
    storedWorkflow({
      steps: [
        { id: "slack", type: "slack_recap", target: { id: "C1", name: "g" } },
        exportStep,
      ],
    });
    mocks.exportMeetingMarkdown.mockResolvedValue({
      status: "ok",
      data: { path: "/exports/Planning.md", sha256: "hash" },
    });

    expect(await runSteps("note_enhanced")).toEqual(["/exports/Planning.md"]);
  });

  it("refuses to export with nothing selected", async () => {
    storedWorkflow({
      steps: [
        {
          ...exportStep,
          options: {
            ...DEFAULT_MARKDOWN_EXPORT_OPTIONS,
            include_memo: false,
            include_summary: false,
            include_transcript: false,
            include_action_items: false,
          },
        },
      ],
    });

    await expect(runSteps("note_enhanced")).rejects.toThrow("at least one");
    expect(mocks.exportMeetingMarkdown).not.toHaveBeenCalled();
  });

  it("moves the note only into a folder that exists", async () => {
    mocks.loadFolderPaths.mockResolvedValue(["Work"]);
    const move = (folderPath: string) =>
      storedWorkflow({
        trigger: "speakers_named",
        steps: [{ id: "move", type: "move_to_folder", folderPath }],
      });

    move("Deleted");
    await expect(runSteps("speakers_named")).rejects.toThrow("Deleted");
    expect(mocks.updateSession).not.toHaveBeenCalled();
    move("Work");
    await runSteps("speakers_named");
    expect(mocks.updateSession).toHaveBeenCalledWith("session-1", {
      folder_id: "Work",
    });
  });

  it("asks for a new summary as the person would", async () => {
    storedWorkflow({
      trigger: "speakers_named",
      steps: [{ id: "regen", type: "regenerate_summary" }],
    });

    await runSteps("speakers_named");

    expect(mocks.requestAutoEnhance).toHaveBeenCalledWith(
      "session-1",
      "regenerate",
      { manual: true },
    );
  });
});
