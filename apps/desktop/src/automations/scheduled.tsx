import { t } from "@lingui/core/macro";
import type { LanguageModel } from "ai";
import { useRef } from "react";

import { md2json } from "@anlg/editor/markdown";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { isAgentProfileStale, updateAgentProfile } from "./agent-profile";
import { loadDigestSessionIds, writeDigest } from "./digest";
import {
  isKnowledgeBaseStale,
  parseKnowledgeTopics,
  updateKnowledgeBase,
} from "./knowledge-base";
import { digestStart, isScheduleDue } from "./schedule";
import type { AutomationRunRecord } from "./types";
import {
  type AutomationWorkflow,
  isWorkflowReady,
  mutateAutomationWorkflows,
  readAutomationWorkflows,
  workflowMatchesNote,
  type WorkflowStep,
} from "./workflows";

import { useLanguageModel } from "~/ai/hooks";
import { getSessionNoteType } from "~/note-types/queries";
import {
  loadSessionContentSnapshot,
  type SessionContentSnapshot,
} from "~/session/content-queries";
import { createSession } from "~/session/queries/creation";
import { getStoredSettingValues } from "~/settings/queries";
import { loadTeams, teamOfFolder } from "~/spaces/queries";

const CHECK_INTERVAL_MS = 60 * 1000;
// A failed profile or knowledge base update waits this long before it is
// tried again.
const PROFILE_RETRY_MS = 60 * 60 * 1000;

/** Scheduled workflows whose time has come, as of `now`. */
export function dueScheduledWorkflows(
  workflows: AutomationWorkflow[],
  now: Date,
): AutomationWorkflow[] {
  return workflows.filter(
    (workflow) =>
      workflow.enabled &&
      workflow.trigger === "schedule" &&
      isWorkflowReady(workflow) &&
      isScheduleDue(workflow.schedule, workflow.lastRun?.at ?? null, now),
  );
}

async function digestSnapshots(
  workflow: AutomationWorkflow,
  since: Date,
  teamSpaceId: string | null,
): Promise<SessionContentSnapshot[]> {
  const snapshots: SessionContentSnapshot[] = [];
  for (const sessionId of await loadDigestSessionIds(since, teamSpaceId)) {
    if (
      workflow.conditions.noteTypeId !== null &&
      !workflowMatchesNote(
        workflow.conditions,
        await getSessionNoteType(sessionId),
      )
    ) {
      continue;
    }
    const snapshot = await loadSessionContentSnapshot(sessionId);
    if (snapshot) snapshots.push(snapshot);
  }
  return snapshots;
}

async function runDigestStep(
  workflow: AutomationWorkflow,
  step: Extract<WorkflowStep, { type: "meeting_digest" }>,
  model: LanguageModel,
  now: Date,
): Promise<string> {
  const folder = step.folderPath.trim();
  const team = teamOfFolder(folder ? await loadTeams() : [], folder);
  const snapshots = await digestSnapshots(
    workflow,
    digestStart(step.period, now),
    team?.spaceId ?? null,
  );
  if (snapshots.length === 0) return t`no meetings to digest`;
  const text = await writeDigest({ period: step.period, snapshots, model });
  const date = now.toLocaleDateString();
  const title =
    step.period === "week" ? t`Weekly recap, ${date}` : t`Daily brief, ${date}`;
  await createSession(title, undefined, {
    raw_md: JSON.stringify(md2json(text)),
    folder_id: folder || undefined,
  });
  return title;
}

/**
 * Runs one scheduled workflow's digests and records the run, failed or not,
 * so a failing workflow waits for its next scheduled time instead of retrying
 * every minute.
 */
export async function runScheduledWorkflow(
  workflow: AutomationWorkflow,
  model: LanguageModel | null,
  now: Date,
): Promise<void> {
  const record: AutomationRunRecord = {
    at: now.toISOString(),
    status: "success",
    detail: "",
  };
  const details: string[] = [];
  for (const step of workflow.steps) {
    if (step.type !== "meeting_digest") continue;
    try {
      if (!model) throw new Error(t`choose an AI model first`);
      details.push(await runDigestStep(workflow, step, model, now));
    } catch (error) {
      record.status = "error";
      details.push(error instanceof Error ? error.message : String(error));
      console.error("[automations] scheduled step failed", error);
    }
  }
  record.detail = details.filter(Boolean).join(" · ") || "ok";
  await mutateAutomationWorkflows((workflows) =>
    workflows.map((entry) =>
      entry.id === workflow.id ? { ...entry, lastRun: record } : entry,
    ),
  );
}

/**
 * Checks every minute while the app is open for scheduled workflows that are
 * due, and runs them one at a time with the selected AI model; also rewrites
 * the agent profile weekly and adds new meetings to the knowledge base daily
 * when their automatic updates are on.
 */
export function ScheduledAutomations() {
  const model = useLanguageModel();
  const modelRef = useRef(model);
  modelRef.current = model;

  useMountEffect(() => {
    let running = false;
    let profileTriedAt = 0;
    let knowledgeTriedAt = 0;
    const check = async () => {
      if (running) return;
      running = true;
      try {
        const now = new Date();
        const { values } = await getStoredSettingValues();
        for (const workflow of dueScheduledWorkflows(
          readAutomationWorkflows(values),
          now,
        )) {
          await runScheduledWorkflow(workflow, modelRef.current, now);
        }
        const model = modelRef.current;
        if (
          model &&
          values.agent_profile_auto_update === true &&
          isAgentProfileStale(values.agent_profile_updated_at ?? "", now) &&
          now.getTime() - profileTriedAt >= PROFILE_RETRY_MS
        ) {
          profileTriedAt = now.getTime();
          await updateAgentProfile({
            model,
            current: values.agent_profile_doc ?? "",
            now,
          });
        }
        if (
          model &&
          values.knowledge_base_enabled === true &&
          isKnowledgeBaseStale(values.knowledge_base_updated_at ?? "", now) &&
          now.getTime() - knowledgeTriedAt >= PROFILE_RETRY_MS
        ) {
          knowledgeTriedAt = now.getTime();
          await updateKnowledgeBase({
            model,
            topics: parseKnowledgeTopics(values.knowledge_base_topics),
            updatedAt: values.knowledge_base_updated_at ?? "",
            now,
          });
        }
      } catch (error) {
        console.error("[automations] scheduled check failed", error);
      } finally {
        running = false;
      }
    };
    // The model and settings load just after the window opens.
    const first = setTimeout(() => void check(), CHECK_INTERVAL_MS / 4);
    const timer = setInterval(() => void check(), CHECK_INTERVAL_MS);
    return () => {
      clearTimeout(first);
      clearInterval(timer);
    };
  });

  return null;
}
