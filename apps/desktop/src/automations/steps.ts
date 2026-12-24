import { t } from "@lingui/core/macro";

import {
  type AutomationPlan,
  type AutomationTrigger,
  commands as localApiCommands,
  type MarkdownExportFile,
  type MarkdownExportOptions,
} from "@anlg/plugin-local-api";

import { hasMarkdownExportContent } from "./markdown-export";
import type { AutomationRunRecord } from "./types";
import {
  type AutomationWorkflow,
  isStepAllowedForTrigger,
  isWorkflowReady,
  mutateAutomationWorkflows,
  readAutomationWorkflows,
  type WorkflowStep,
  type WorkflowTrigger,
} from "./workflows";

import { normalizeFolderPath } from "~/session/folders";
import { getStoredSettingValues, setSettingValue } from "~/settings/queries";

const MAX_PROCESSED_SESSIONS = 50;

/** The enabled workflows `trigger` sets off that have a step to run. */
export async function readTriggeredWorkflows(
  trigger: AutomationTrigger,
): Promise<AutomationWorkflow[]> {
  const { values } = await getStoredSettingValues();
  return readAutomationWorkflows(values).filter(
    (workflow) =>
      workflow.enabled &&
      workflow.trigger === trigger &&
      workflow.steps.some((step) => isRunnableStep(step, trigger)),
  );
}

/** The scheduled workflows that are on and ready, due or not. */
export function scheduledWorkflows(
  workflows: AutomationWorkflow[],
): AutomationWorkflow[] {
  return workflows.filter(
    (workflow) =>
      workflow.enabled &&
      workflow.trigger === "schedule" &&
      isWorkflowReady(workflow),
  );
}

/** `workflow` as the core reads it, for a run about `sessionId`. */
export function automationPlan(
  workflow: AutomationWorkflow,
  sessionId?: string,
): AutomationPlan {
  return {
    id: workflow.id,
    conditional:
      workflow.conditions.noteTypeId !== null || workflow.trigger === "tagged",
    schedule: workflow.schedule,
    steps: workflow.steps
      .filter((step) => isRunnableStep(step, workflow.trigger))
      .map((step) => ({
        id: step.id,
        exports: step.type === "markdown_export",
      })),
    lastRunAt: workflow.lastRun?.at ?? null,
    processed:
      sessionId !== undefined &&
      workflow.processedSessionIds.includes(sessionId),
  };
}

function isRunnableStep(step: WorkflowStep, trigger: WorkflowTrigger) {
  return (
    step.type !== "summary_template" &&
    isStepAllowedForTrigger(step.type, trigger)
  );
}

export function saveWorkflowRun(
  workflowId: string,
  record: AutomationRunRecord,
): Promise<void> {
  return updateWorkflow(workflowId, (workflow) => ({
    ...workflow,
    lastRun: record,
  }));
}

export function saveProcessedSession(
  workflowId: string,
  sessionId: string,
): Promise<void> {
  return updateWorkflow(workflowId, (workflow) => ({
    ...workflow,
    processedSessionIds: workflow.processedSessionIds.includes(sessionId)
      ? workflow.processedSessionIds
      : [...workflow.processedSessionIds, sessionId].slice(
          -MAX_PROCESSED_SESSIONS,
        ),
  }));
}

function updateWorkflow(
  workflowId: string,
  update: (workflow: AutomationWorkflow) => AutomationWorkflow,
): Promise<void> {
  return mutateAutomationWorkflows((workflows) =>
    workflows.map((workflow) =>
      workflow.id === workflowId ? update(workflow) : workflow,
    ),
  );
}

/** Runs one step on a note and says what it did. */
export async function runWorkflowStep(
  sessionId: string,
  workflow: AutomationWorkflow,
  step: WorkflowStep,
): Promise<string> {
  switch (step.type) {
    case "markdown_export":
      return executeMarkdownExportStep(
        sessionId,
        step,
        workflowStepKey(workflow, step, sessionId),
      );
    case "regenerate_summary":
      return regenerateSummary(sessionId);
    case "move_to_folder":
      return moveToFolder(sessionId, step.folderPath);
    case "summary_template":
    case "meeting_digest":
      return "";
  }
}

async function regenerateSummary(sessionId: string): Promise<string> {
  const { getEnhancerService } = await import("~/services/enhancer");
  const service = getEnhancerService();
  if (service) {
    await service.requestAutoEnhance(sessionId, "regenerate", { manual: true });
  } else {
    const { requestMainAutoEnhance } = await import("~/ai/task-window-sync");
    await requestMainAutoEnhance(sessionId, "regenerate", { manual: true });
  }
  return t`summary regeneration requested`;
}

async function moveToFolder(
  sessionId: string,
  folderPath: string,
): Promise<string> {
  const path = normalizeFolderPath(folderPath);
  if (!path) {
    throw new Error(t`choose a folder first`);
  }
  const [{ loadFolderPaths }, { updateSession }] = await Promise.all([
    import("~/session/queries/folders"),
    import("~/session/queries/sessions"),
  ]);
  if (!(await loadFolderPaths()).includes(path)) {
    throw new Error(t`folder ${path} no longer exists`);
  }
  await updateSession(sessionId, { folder_id: path });
  return t`moved to ${path}`;
}

async function executeMarkdownExportStep(
  sessionId: string,
  step: Extract<WorkflowStep, { type: "markdown_export" }>,
  stepKey: string,
): Promise<string> {
  const directory = step.directory.trim();
  if (!directory) {
    throw new Error(t`choose an export folder first`);
  }
  if (step.options && !hasMarkdownExportContent(step.options)) {
    throw new Error(t`choose at least one element to export`);
  }
  return await executeConfiguredMarkdownExport(
    sessionId,
    directory,
    step.options,
    stepKey,
  );
}

/** The Markdown export starter, when it is on. */
export async function runStarterExport(sessionId: string): Promise<void> {
  const { values } = await getStoredSettingValues();
  if (!values.automation_markdown_export_enabled) {
    return;
  }
  const directory = (values.automation_markdown_export_directory ?? "").trim();
  if (!directory || (await isSensitive(sessionId))) {
    return;
  }

  const record: AutomationRunRecord = {
    at: new Date().toISOString(),
    status: "success",
    detail: "",
  };
  try {
    record.detail = await executeMarkdownExport(sessionId, directory);
  } catch (error) {
    record.status = "error";
    record.detail = error instanceof Error ? error.message : String(error);
    console.error("[automations] markdown export failed", error);
  }
  await setSettingValue(
    "automation_markdown_export_last_run",
    JSON.stringify(record),
  );
}

export async function isSensitive(sessionId: string): Promise<boolean> {
  const { loadSensitiveSessionIds } = await import("~/session/sensitive");
  return (await loadSensitiveSessionIds()).has(sessionId);
}

async function executeMarkdownExport(
  sessionId: string,
  directory: string,
  options?: MarkdownExportOptions,
): Promise<string> {
  return (await exportMarkdownFile(sessionId, directory, options, null)).path;
}

async function exportMarkdownFile(
  sessionId: string,
  directory: string,
  options: MarkdownExportOptions | undefined,
  previous: MarkdownExportFile | null,
): Promise<MarkdownExportFile> {
  const result = await localApiCommands.exportMeetingMarkdown(
    sessionId,
    directory,
    options ?? null,
    previous,
  );
  if (result.status === "error") {
    throw new Error(result.error);
  }
  return result.data;
}

type StoredMarkdownExportFile = MarkdownExportFile & { key: string };

const MAX_MARKDOWN_EXPORT_FILES = 200;

function workflowStepKey(
  workflow: AutomationWorkflow,
  step: WorkflowStep,
  sessionId: string,
): string {
  return `${workflow.id}:${step.id}:${sessionId}`;
}

// A changed title renames the file, so the exporter replaces the one this step
// wrote last time unless another step now writes to that path.
async function executeConfiguredMarkdownExport(
  sessionId: string,
  directory: string,
  options: MarkdownExportOptions | undefined,
  key: string,
): Promise<string> {
  return await serializeSettingsUpdate(async () => {
    const { values } = await getStoredSettingValues();
    const files = parseMarkdownExportFiles(
      values.automation_markdown_export_files,
    );
    const others = files.filter((file) => file.key !== key);
    const previous = files.find((file) => file.key === key);
    const replaceable =
      previous &&
      !others.some(
        (file) => file.path.toLowerCase() === previous.path.toLowerCase(),
      )
        ? {
            path: previous.path,
            sha256: previous.sha256,
            notes_sha256: previous.notes_sha256 ?? null,
          }
        : null;
    const file = await exportMarkdownFile(
      sessionId,
      directory,
      options,
      replaceable,
    );
    await setSettingValue(
      "automation_markdown_export_files",
      JSON.stringify(
        [...others, { key, ...file }].slice(-MAX_MARKDOWN_EXPORT_FILES),
      ),
    );
    return file.path;
  });
}

let settingsUpdates: Promise<unknown> = Promise.resolve();

// Concurrent runs read and rewrite the same stored list, so run each
// read-modify-write after the previous one finishes.
function serializeSettingsUpdate<T>(update: () => Promise<T>): Promise<T> {
  const next = settingsUpdates.then(update, update);
  settingsUpdates = next.catch(() => undefined);
  return next;
}

function parseMarkdownExportFiles(
  value: string | undefined,
): StoredMarkdownExportFile[] {
  if (!value) {
    return [];
  }
  try {
    const parsed: unknown = JSON.parse(value);
    return Array.isArray(parsed)
      ? parsed.filter(
          (entry): entry is StoredMarkdownExportFile =>
            typeof entry === "object" &&
            entry !== null &&
            ["key", "path", "sha256"].every(
              (field) =>
                typeof (entry as Record<string, unknown>)[field] === "string",
            ),
        )
      : [];
  } catch {
    return [];
  }
}
