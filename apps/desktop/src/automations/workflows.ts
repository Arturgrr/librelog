import { t } from "@lingui/core/macro";

import type { MarkdownExportOptions } from "@anlg/plugin-local-api";

import {
  DEFAULT_MARKDOWN_EXPORT_OPTIONS,
  hasMarkdownExportContent,
  parseMarkdownExportOptions,
} from "./markdown-export";
import type { AutomationRunRecord } from "./types";

import type { NoteTypeSelection } from "~/note-types/queries";
import {
  getStoredSettingValues,
  setSettingValues,
  useStoredSettingValue,
} from "~/settings/queries";
import { id } from "~/shared/utils";

const WORKFLOW_TRIGGERS = [
  "note_enhanced",
  "meeting_completed",
  "speakers_named",
  "tagged",
  "schedule",
] as const;
export type WorkflowTrigger = (typeof WORKFLOW_TRIGGERS)[number];

/** When a scheduled workflow runs: every day, or one day a week, at a local time. */
export type WorkflowSchedule = {
  frequency: "daily" | "weekly";
  /** 0 is Sunday, as `Date.getDay`; read only when weekly. */
  weekday: number;
  /** "HH:MM", 24-hour, local time. */
  time: string;
};

export const DEFAULT_WORKFLOW_SCHEDULE: WorkflowSchedule = {
  frequency: "weekly",
  weekday: 5,
  time: "17:00",
};

export type DigestPeriod = "day" | "week";

export type WorkflowStep =
  | {
      id: string;
      type: "markdown_export";
      directory: string;
      options?: MarkdownExportOptions;
    }
  | { id: string; type: "summary_template"; templateId: string }
  | { id: string; type: "regenerate_summary" }
  | { id: string; type: "move_to_folder"; folderPath: string }
  | {
      id: string;
      type: "meeting_digest";
      period: DigestPeriod;
      /** Where the digest note goes; empty for no folder. */
      folderPath: string;
    };

export type WorkflowStepType = WorkflowStep["type"];

export type AutomationWorkflow = {
  id: string;
  title: string;
  enabled: boolean;
  trigger: WorkflowTrigger;
  /** Read only for the schedule trigger. */
  schedule: WorkflowSchedule;
  /** The folder, or one above it, the tagged trigger waits for. */
  tag: string;
  conditions: { noteTypeId: string | null; noteSubtypeId: string | null };
  steps: WorkflowStep[];
  lastRun: AutomationRunRecord | null;
  processedSessionIds: string[];
  chatGroupId: string | null;
};

export function createEmptyWorkflow(
  overrides: Partial<AutomationWorkflow> = {},
): AutomationWorkflow {
  return {
    id: overrides.id ?? id(),
    title: overrides.title ?? t`Untitled automation`,
    enabled: overrides.enabled ?? false,
    trigger: overrides.trigger ?? "note_enhanced",
    schedule: overrides.schedule ?? DEFAULT_WORKFLOW_SCHEDULE,
    tag: overrides.tag ?? "",
    conditions: overrides.conditions ?? EVERY_NOTE,
    steps: overrides.steps ?? [],
    lastRun: overrides.lastRun ?? null,
    processedSessionIds: overrides.processedSessionIds ?? [],
    chatGroupId: overrides.chatGroupId ?? null,
  };
}

const EVERY_NOTE: AutomationWorkflow["conditions"] = {
  noteTypeId: null,
  noteSubtypeId: null,
};

export function createWorkflowStep(type: WorkflowStepType): WorkflowStep {
  switch (type) {
    case "markdown_export":
      return {
        id: id(),
        type,
        directory: "",
        options: { ...DEFAULT_MARKDOWN_EXPORT_OPTIONS },
      };
    case "summary_template":
      return { id: id(), type, templateId: "" };
    case "regenerate_summary":
      return { id: id(), type };
    case "move_to_folder":
      return { id: id(), type, folderPath: "" };
    case "meeting_digest":
      return { id: id(), type, period: "week", folderPath: "" };
  }
}

// The template step is read when a summary is generated, so it belongs to the
// flow that precedes the first summary. A summary is generated when the
// meeting ends anyway, and regenerating from a summary-ready flow would
// trigger itself again, so regenerating belongs to naming speakers only. A
// schedule has no note of its own, so it only writes digests, which read many.
export function isStepAllowedForTrigger(
  type: WorkflowStepType,
  trigger: WorkflowTrigger,
): boolean {
  if (trigger === "schedule") return type === "meeting_digest";
  switch (type) {
    case "summary_template":
      return trigger === "meeting_completed";
    case "regenerate_summary":
      return trigger === "speakers_named";
    case "meeting_digest":
      return false;
    default:
      return true;
  }
}

export function isWorkflowStepReady(step: WorkflowStep): boolean {
  switch (step.type) {
    case "markdown_export":
      return (
        step.directory.trim().length > 0 &&
        hasMarkdownExportContent(
          step.options ?? DEFAULT_MARKDOWN_EXPORT_OPTIONS,
        )
      );
    case "summary_template":
      return step.templateId.length > 0;
    case "regenerate_summary":
      return true;
    case "move_to_folder":
      return step.folderPath.trim().length > 0;
    case "meeting_digest":
      return true;
  }
}

export function isWorkflowReady(workflow: AutomationWorkflow): boolean {
  return (
    workflow.steps.length > 0 &&
    (workflow.trigger !== "schedule" || isValidSchedule(workflow.schedule)) &&
    (workflow.trigger !== "tagged" || workflow.tag !== "") &&
    workflow.steps.every(
      (step) =>
        isWorkflowStepReady(step) &&
        isStepAllowedForTrigger(step.type, workflow.trigger),
    )
  );
}

export function workflowMatchesNote(
  conditions: AutomationWorkflow["conditions"],
  note: NoteTypeSelection,
): boolean {
  return (
    (conditions.noteTypeId === null || conditions.noteTypeId === note.typeId) &&
    (conditions.noteSubtypeId === null ||
      conditions.noteSubtypeId === note.subtypeId)
  );
}

// Most specific first: subtype, then type, then every note; list order breaks
// ties.
export function workflowSummaryTemplateIds(
  workflows: AutomationWorkflow[],
  note: NoteTypeSelection,
): string[] {
  return workflows
    .filter(
      (workflow) =>
        workflow.enabled &&
        isStepAllowedForTrigger("summary_template", workflow.trigger) &&
        workflowMatchesNote(workflow.conditions, note),
    )
    .map((workflow, index) => ({
      index,
      specificity: workflow.conditions.noteSubtypeId
        ? 2
        : workflow.conditions.noteTypeId
          ? 1
          : 0,
      templateIds: workflow.steps.flatMap((step) =>
        step.type === "summary_template" && step.templateId
          ? [step.templateId]
          : [],
      ),
    }))
    .sort(
      (left, right) =>
        right.specificity - left.specificity || left.index - right.index,
    )
    .flatMap((candidate) => candidate.templateIds);
}

export function parseAutomationWorkflows(
  value: string | undefined,
): AutomationWorkflow[] {
  if (!value) {
    return [];
  }
  try {
    const parsed = JSON.parse(value);
    if (!Array.isArray(parsed)) {
      return [];
    }
    return parsed.flatMap((item) => {
      const workflow = parseWorkflow(item);
      return workflow ? [workflow] : [];
    });
  } catch {
    return [];
  }
}

export function serializeAutomationWorkflows(
  workflows: AutomationWorkflow[],
): string {
  return JSON.stringify(workflows);
}

// Released builds read `automation_workflows` with a parser that turns an
// unknown trigger into note_enhanced and drops conditions and unknown steps,
// then rewrite the list. Workflows they cannot read faithfully live in
// `automation_workflows_extended`, which they never load, together with the
// list order across both keys.
const LEGACY_TRIGGERS: readonly WorkflowTrigger[] = [
  "note_enhanced",
  "meeting_completed",
];

function isLegacyReadable(workflow: AutomationWorkflow): boolean {
  return (
    LEGACY_TRIGGERS.includes(workflow.trigger) &&
    workflow.conditions.noteTypeId === null &&
    workflow.steps.every((step) => step.type === "markdown_export")
  );
}

type StoredWorkflowValues = {
  automation_workflows?: string;
  automation_workflows_extended?: string;
};

export function readAutomationWorkflows(
  values: StoredWorkflowValues,
): AutomationWorkflow[] {
  const extended = parseExtendedWorkflows(values.automation_workflows_extended);
  const extendedIds = new Set(
    extended.workflows.map((workflow) => workflow.id),
  );
  const workflows = [
    ...extended.workflows,
    ...parseAutomationWorkflows(values.automation_workflows).filter(
      (workflow) => !extendedIds.has(workflow.id),
    ),
  ];
  const rank = new Map(extended.order.map((id, index) => [id, index]));
  // Older builds add workflows to the front of the list, so ones missing
  // from the saved order go first.
  return workflows
    .map((workflow, index) => ({
      workflow,
      rank: rank.get(workflow.id) ?? -1,
      index,
    }))
    .sort((left, right) =>
      left.rank === -1 && right.rank === -1
        ? left.index - right.index
        : left.rank - right.rank,
    )
    .map(({ workflow }) => workflow);
}

export function serializeStoredAutomationWorkflows(
  workflows: AutomationWorkflow[],
): Required<StoredWorkflowValues> {
  return {
    automation_workflows: serializeAutomationWorkflows(
      workflows.filter(isLegacyReadable),
    ),
    automation_workflows_extended: JSON.stringify({
      order: workflows.map((workflow) => workflow.id),
      workflows: workflows.filter((workflow) => !isLegacyReadable(workflow)),
    }),
  };
}

function parseExtendedWorkflows(value: string | undefined): {
  order: string[];
  workflows: AutomationWorkflow[];
} {
  try {
    const parsed: unknown = value ? JSON.parse(value) : null;
    if (!isRecord(parsed)) return { order: [], workflows: [] };
    return {
      order: Array.isArray(parsed.order)
        ? parsed.order.filter((id): id is string => typeof id === "string")
        : [],
      workflows: Array.isArray(parsed.workflows)
        ? parsed.workflows.flatMap((item) => {
            const workflow = parseWorkflow(item);
            return workflow ? [workflow] : [];
          })
        : [],
    };
  } catch {
    return { order: [], workflows: [] };
  }
}

export async function saveAutomationWorkflows(
  workflows: AutomationWorkflow[],
): Promise<void> {
  await setSettingValues(serializeStoredAutomationWorkflows(workflows));
}

export function useAutomationWorkflows(): AutomationWorkflow[] {
  const legacy = useStoredSettingValue("automation_workflows").value;
  const extended = useStoredSettingValue("automation_workflows_extended").value;
  return readAutomationWorkflows({
    automation_workflows: legacy,
    automation_workflows_extended: extended,
  });
}

function parseWorkflow(value: unknown): AutomationWorkflow | null {
  if (!isRecord(value) || typeof value.id !== "string") {
    return null;
  }

  const trigger =
    WORKFLOW_TRIGGERS.find((candidate) => candidate === value.trigger) ??
    "note_enhanced";
  const steps = Array.isArray(value.steps)
    ? value.steps.flatMap((step) => {
        const parsed = parseStep(step);
        return parsed ? [parsed] : [];
      })
    : [];

  return {
    id: value.id,
    title:
      typeof value.title === "string" ? value.title : t`Untitled automation`,
    enabled: value.enabled === true,
    trigger,
    schedule: parseSchedule(value.schedule),
    tag: typeof value.tag === "string" ? value.tag : "",
    conditions: parseConditions(value.conditions),
    steps,
    lastRun: parseLastRun(value.lastRun),
    processedSessionIds: Array.isArray(value.processedSessionIds)
      ? value.processedSessionIds.filter(
          (entry): entry is string => typeof entry === "string",
        )
      : [],
    chatGroupId:
      typeof value.chatGroupId === "string" ? value.chatGroupId : null,
  };
}

function parseStep(value: unknown): WorkflowStep | null {
  if (!isRecord(value) || typeof value.id !== "string") {
    return null;
  }
  if (value.type === "markdown_export") {
    return {
      id: value.id,
      type: "markdown_export",
      directory: typeof value.directory === "string" ? value.directory : "",
      ...(value.options !== undefined
        ? { options: parseMarkdownExportOptions(value.options) }
        : {}),
    };
  }
  if (value.type === "summary_template") {
    return {
      id: value.id,
      type: "summary_template",
      templateId: typeof value.templateId === "string" ? value.templateId : "",
    };
  }
  if (value.type === "regenerate_summary") {
    return { id: value.id, type: "regenerate_summary" };
  }
  if (value.type === "move_to_folder") {
    return {
      id: value.id,
      type: "move_to_folder",
      folderPath: typeof value.folderPath === "string" ? value.folderPath : "",
    };
  }
  if (value.type === "meeting_digest") {
    return {
      id: value.id,
      type: "meeting_digest",
      period: value.period === "day" ? "day" : "week",
      folderPath: typeof value.folderPath === "string" ? value.folderPath : "",
    };
  }
  return null;
}

const TIME = /^([01]\d|2[0-3]):([0-5]\d)$/;

export function isValidSchedule(schedule: WorkflowSchedule): boolean {
  return (
    TIME.test(schedule.time) &&
    Number.isInteger(schedule.weekday) &&
    schedule.weekday >= 0 &&
    schedule.weekday <= 6
  );
}

function parseSchedule(value: unknown): WorkflowSchedule {
  if (!isRecord(value)) return DEFAULT_WORKFLOW_SCHEDULE;
  const schedule: WorkflowSchedule = {
    frequency: value.frequency === "daily" ? "daily" : "weekly",
    weekday:
      typeof value.weekday === "number"
        ? value.weekday
        : DEFAULT_WORKFLOW_SCHEDULE.weekday,
    time:
      typeof value.time === "string"
        ? value.time
        : DEFAULT_WORKFLOW_SCHEDULE.time,
  };
  return isValidSchedule(schedule) ? schedule : DEFAULT_WORKFLOW_SCHEDULE;
}

function parseConditions(value: unknown): AutomationWorkflow["conditions"] {
  if (
    !isRecord(value) ||
    typeof value.noteTypeId !== "string" ||
    !value.noteTypeId
  ) {
    return EVERY_NOTE;
  }
  return {
    noteTypeId: value.noteTypeId,
    noteSubtypeId:
      typeof value.noteSubtypeId === "string" && value.noteSubtypeId
        ? value.noteSubtypeId
        : null,
  };
}

function parseLastRun(value: unknown): AutomationRunRecord | null {
  if (
    isRecord(value) &&
    typeof value.at === "string" &&
    (value.status === "success" || value.status === "error") &&
    typeof value.detail === "string"
  ) {
    return {
      at: value.at,
      status: value.status,
      detail: value.detail,
    };
  }
  return null;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

let workflowWriteQueue: Promise<void> = Promise.resolve();

export function mutateAutomationWorkflows(
  update: (workflows: AutomationWorkflow[]) => AutomationWorkflow[],
): Promise<void> {
  const next = workflowWriteQueue.then(async () => {
    const { values } = await getStoredSettingValues();
    await saveAutomationWorkflows(update(readAutomationWorkflows(values)));
  });
  workflowWriteQueue = next.catch(() => {});
  return next;
}

/** Follows a folder that moved, or null when it was deleted. */
export function renameWorkflowFolders(
  change: (path: string) => string | null,
): Promise<void> {
  return mutateAutomationWorkflows((workflows) =>
    workflows.map((workflow) => {
      const tag = workflow.tag && (change(workflow.tag) ?? "");
      const steps = workflow.steps.map((step) =>
        "folderPath" in step && step.folderPath
          ? { ...step, folderPath: change(step.folderPath) ?? "" }
          : step,
      );
      // Without its folder it waits for the person to choose another.
      const lostTrigger = tag === "" && workflow.tag !== "";
      return {
        ...workflow,
        tag,
        steps,
        enabled: workflow.enabled && !lostTrigger,
      };
    }),
  );
}
