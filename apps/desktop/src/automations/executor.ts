import type { LanguageModel } from "ai";

import {
  type AutomationEffect,
  type AutomationEvent,
  commands as localApiCommands,
  events as localApiEvents,
} from "@anlg/plugin-local-api";

import { updateAgentProfile } from "./agent-profile";
import { runDigestStep } from "./digest-step";
import { parseKnowledgeTopics, updateKnowledgeBase } from "./knowledge-base";
import { hasWorkflowRun, markWorkflowRun } from "./runs";
import {
  automationPlan,
  isSensitive,
  readTriggeredWorkflows,
  runStarterExport,
  runWorkflowStep,
  saveProcessedSession,
  saveWorkflowRun,
  scheduledWorkflows,
} from "./steps";
import {
  type AutomationWorkflow,
  readAutomationWorkflows,
  workflowMatchesNote,
} from "./workflows";

import { loadSessionFolders } from "~/folders/membership";
import { folderKey, inFolder } from "~/folders/names";
import { getSessionNoteType } from "~/note-types/queries";
import { getStoredSettingValues } from "~/settings/queries";

const RETRY_MS = 1000;

// A window's attach must not overtake that of the mount before it.
let attaching: Promise<unknown> = Promise.resolve();

/**
 * Carries out what the automations core (`crates/automation-runtime`) asks for:
 * reads settings and notes, runs steps, calls the selected AI model, and
 * answers. What runs, when and in which order is the core's alone. Returns how
 * to stop.
 */
export function startAutomationExecutor(
  getModel: () => LanguageModel | null,
): () => void {
  let stopped = false;
  let executor: number | null = null;
  let retry: ReturnType<typeof setTimeout> | undefined;
  // The workflows as they were when each kind of run read them.
  let triggered: AutomationWorkflow[] = [];
  let scheduled: AutomationWorkflow[] = [];

  const attach = async () => {
    await listening.catch(() => {});
    if (stopped) return;
    try {
      const result = await localApiCommands.attachAutomations();
      if (result.status === "error") throw new Error(result.error);
      executor = result.data;
    } catch (error) {
      reattach(error);
      return;
    }
    await dispatch(executor, []);
  };

  const enqueueAttach = () => {
    attaching = attaching.then(attach);
  };

  // The core gives up what this window was doing when it attaches again, so a
  // lost answer can't hold the runs that wait.
  const reattach = (error: unknown) => {
    console.error("[automations] core unreachable", error);
    executor = null;
    if (stopped) return;
    clearTimeout(retry);
    retry = setTimeout(enqueueAttach, RETRY_MS);
  };

  const dispatch = async (from: number, events: AutomationEvent[]) => {
    if (stopped || from !== executor) return;
    let effects: AutomationEffect[] | null;
    try {
      const result = await localApiCommands.dispatchAutomations(from, events);
      if (result.status === "error") throw new Error(result.error);
      effects = result.data;
    } catch (error) {
      if (from === executor) reattach(error);
      return;
    }
    // Another window carries the effects out now.
    if (effects === null) {
      if (from === executor) executor = null;
      return;
    }
    for (const effect of effects) void carryOut(from, effect);
  };

  const carryOut = async (from: number, effect: AutomationEffect) => {
    let answer: AutomationEvent;
    try {
      answer = await perform(effect);
    } catch (error) {
      console.error(`[automations] ${effect.type} failed`, error);
      answer = {
        type: "failed",
        run: effect.run,
        message: error instanceof Error ? error.message : String(error),
      };
    }
    await dispatch(from, [
      { type: "modelReady", ready: getModel() !== null },
      answer,
    ]);
  };

  const perform = async (
    effect: AutomationEffect,
  ): Promise<AutomationEvent> => {
    const { run } = effect;
    switch (effect.type) {
      case "exportStarter":
        await runStarterExport(effect.session);
        return { type: "starterExported", run };
      case "readWorkflows":
        triggered = await readTriggeredWorkflows(effect.trigger);
        return {
          type: "workflowsRead",
          run,
          workflows: triggered.map((workflow) =>
            automationPlan(workflow, effect.session),
          ),
        };
      case "checkNote":
        return {
          type: "noteChecked",
          run,
          matches: await matchesNote(
            find(triggered, effect.workflow),
            effect.session,
          ),
        };
      case "checkRan":
        return {
          type: "ranChecked",
          run,
          ran: await hasWorkflowRun(effect.session, effect.workflow),
        };
      case "checkSensitive":
        return {
          type: "sensitiveChecked",
          run,
          sensitive: await isSensitive(effect.session),
        };
      case "runStep": {
        const workflow = find(triggered, effect.workflow);
        return {
          type: "stepRan",
          run,
          detail: await runWorkflowStep(
            effect.session,
            workflow,
            find(workflow.steps, effect.step),
          ),
        };
      }
      case "markProcessed":
        if (effect.forever) {
          await markWorkflowRun(effect.session, effect.workflow);
        }
        await saveProcessedSession(effect.workflow, effect.session);
        return { type: "markedProcessed", run };
      case "saveRun":
        await saveWorkflowRun(effect.workflow, effect.record);
        return { type: "runSaved", run };
      case "readSchedule": {
        const { values } = await getStoredSettingValues();
        scheduled = scheduledWorkflows(readAutomationWorkflows(values));
        return {
          type: "scheduleRead",
          run,
          workflows: scheduled.map((workflow) => automationPlan(workflow)),
          profile: {
            enabled: values.agent_profile_auto_update === true,
            updatedAt: values.agent_profile_updated_at ?? "",
          },
          knowledge: {
            enabled: values.knowledge_base_enabled === true,
            updatedAt: values.knowledge_base_updated_at ?? "",
          },
        };
      }
      case "runDigest": {
        const workflow = find(scheduled, effect.workflow);
        return {
          type: "stepRan",
          run,
          detail: await runDigestStep(
            workflow,
            find(workflow.steps, effect.step),
            getModel(),
            new Date(effect.at),
          ),
        };
      }
      case "updateProfile": {
        const model = getModel();
        const { values } = await getStoredSettingValues();
        if (model) {
          await updateAgentProfile({
            model,
            current: values.agent_profile_doc ?? "",
            now: new Date(effect.at),
          });
        }
        return { type: "updated", run };
      }
      case "updateKnowledge": {
        const model = getModel();
        const { values } = await getStoredSettingValues();
        if (model) {
          await updateKnowledgeBase({
            model,
            topics: parseKnowledgeTopics(values.knowledge_base_topics),
            updatedAt: values.knowledge_base_updated_at ?? "",
            now: new Date(effect.at),
          });
        }
        return { type: "updated", run };
      }
    }
  };

  const listening = localApiEvents.automationsWaiting.listen(() => {
    if (executor !== null) void dispatch(executor, []);
  });
  listening.catch((error) =>
    console.error("[automations] could not listen", error),
  );
  enqueueAttach();

  return () => {
    stopped = true;
    clearTimeout(retry);
    listening.then((unlisten) => unlisten()).catch(() => {});
  };
}

async function matchesNote(
  workflow: AutomationWorkflow,
  sessionId: string,
): Promise<boolean> {
  if (
    workflow.trigger === "tagged" &&
    // By key, as an automation from before kept a tag's name.
    !inFolder(
      (await loadSessionFolders(sessionId)).map(folderKey),
      folderKey(workflow.tag),
    )
  ) {
    return false;
  }
  return workflowMatchesNote(
    workflow.conditions,
    await getSessionNoteType(sessionId),
  );
}

function find<T extends { id: string }>(items: T[], id: string): T {
  const item = items.find((candidate) => candidate.id === id);
  if (!item) throw new Error(`Unknown automation part ${id}`);
  return item;
}
