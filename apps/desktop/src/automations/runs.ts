import { executeTransaction, liveQueryClient } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";

// Named for the first trigger that ran once per note; notes already hold it.
const RAN_WORKFLOWS_PATH = "$.speakers_named_workflow_ids";

// Kept with the note rather than in the workflow's bounded processed list, so
// an old note never runs a once-per-note workflow twice.
export async function hasWorkflowRun(
  sessionId: string,
  workflowId: string,
): Promise<boolean> {
  return (await loadRanWorkflowIds(sessionId)).includes(workflowId);
}

export function markWorkflowRun(
  sessionId: string,
  workflowId: string,
): Promise<void> {
  return enqueueDatabaseWrite(`session:${sessionId}`, async () => {
    const ran = await loadRanWorkflowIds(sessionId);
    if (ran.includes(workflowId)) return;
    await executeTransaction([
      {
        sql: `
          UPDATE sessions
          SET metadata_json = json_set(
            CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END,
            '${RAN_WORKFLOWS_PATH}',
            json(?)
          )
          WHERE id = ? AND deleted_at IS NULL
        `,
        params: [JSON.stringify([...ran, workflowId]), sessionId],
      },
    ]);
  });
}

async function loadRanWorkflowIds(sessionId: string): Promise<string[]> {
  const rows = await liveQueryClient.execute<{ ran: string | null }>(
    `
      SELECT CASE WHEN json_valid(metadata_json)
        THEN json_extract(metadata_json, '${RAN_WORKFLOWS_PATH}')
      END AS ran
      FROM sessions
      WHERE id = ?
    `,
    [sessionId],
  );
  try {
    const parsed: unknown = JSON.parse(rows[0]?.ran ?? "[]");
    return Array.isArray(parsed)
      ? parsed.filter((id): id is string => typeof id === "string")
      : [];
  } catch {
    return [];
  }
}
