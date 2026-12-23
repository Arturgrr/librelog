import { t } from "@lingui/core/macro";
import type { LanguageModel } from "ai";

import { md2json } from "@anlg/editor/markdown";

import { loadDigestSessionIds, writeDigest } from "./digest";
import {
  type AutomationWorkflow,
  type DigestPeriod,
  workflowMatchesNote,
  type WorkflowStep,
} from "./workflows";

import { getSessionNoteType } from "~/note-types/queries";
import {
  loadSessionContentSnapshot,
  type SessionContentSnapshot,
} from "~/session/content-queries";
import { createSession } from "~/session/queries/creation";
import { loadTeams, teamOfFolder } from "~/spaces/queries";

const DAY_MS = 24 * 60 * 60 * 1000;

/** The start of the meetings a digest of `period` covers, ending `now`. */
export function digestStart(period: DigestPeriod, now: Date): Date {
  return new Date(now.getTime() - (period === "day" ? 1 : 7) * DAY_MS);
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

/** Writes the digest note of `step`, as of `now`, and returns its title. */
export async function runDigestStep(
  workflow: AutomationWorkflow,
  step: WorkflowStep,
  model: LanguageModel | null,
  now: Date,
): Promise<string> {
  if (step.type !== "meeting_digest") return "";
  if (!model) throw new Error(t`choose an AI model first`);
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
