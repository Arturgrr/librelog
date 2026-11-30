import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { Button } from "@anlg/ui/components/ui/button";

import { executeTransaction, liveQueryClient } from "~/db";
import { getEnhancerService } from "~/services/enhancer";
import { useRegenerateTranscript } from "~/session/components/note-input/transcript/actions";
import { SettingsPageTitle } from "~/settings/page-title";
import { useTabs } from "~/store/zustand/tabs";
import { useListener } from "~/stt/contexts";

export const RECOVERY_QUERY_KEY = ["recovery-center"] as const;
const DISMISSED_PREFIX = "recovery_dismissed:";
const PENDING_SUMMARY_PREFIX = "auto_enhance_pending:";

export type RecoveryItem = {
  /** `import`: a recording import that failed; `transcription` and `summary`: work stuck for 10 minutes. */
  kind: "import" | "transcription" | "summary";
  key: string;
  session_id: string;
  title: string;
  stage: "transcript" | "summary";
  detail: string | null;
  at: string;
};

// Work counts as stuck after 10 minutes without progress; a failed import
// is listed at once. Dismissed rows stay hidden.
const RECOVERY_SQL = `
  SELECT * FROM (
    SELECT 'import' AS kind, job.id AS key, job.meeting_id AS session_id, session.title,
      CASE WHEN job.summary_status = 'failed' OR job.error LIKE 'summarizing%'
        THEN 'summary' ELSE 'transcript' END AS stage,
      job.error AS detail,
      strftime('%Y-%m-%dT%H:%M:%SZ', job.updated_at, 'unixepoch') AS at
    FROM local_recording_import_jobs AS job
    JOIN sessions AS session ON session.id = job.meeting_id AND session.deleted_at IS NULL
    WHERE job.processing_status = 'failed'
    UNION ALL
    SELECT 'transcription', audio.session_id, audio.session_id, session.title, 'transcript',
      NULL, audio.updated_at
    FROM session_attachments AS audio
    JOIN sessions AS session ON session.id = audio.session_id AND session.deleted_at IS NULL
    WHERE audio.source_type = 'session_audio' AND audio.source_id = 'primary'
      AND audio.deleted_at IS NULL AND json_valid(audio.metadata_json)
      AND json_extract(audio.metadata_json, '$.transcript_status') = 'processing'
      AND audio.updated_at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-10 minutes')
    UNION ALL
    SELECT 'summary', session.id, session.id, session.title, 'summary', NULL, setting.updated_at
    FROM app_settings AS setting
    JOIN sessions AS session
      ON session.id = substr(setting.id, length('${PENDING_SUMMARY_PREFIX}') + 1)
      AND session.deleted_at IS NULL
    WHERE setting.id LIKE '${PENDING_SUMMARY_PREFIX}%'
      AND setting.updated_at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-10 minutes')
  ) AS item
  WHERE NOT EXISTS (
    SELECT 1 FROM app_settings AS dismissed
    WHERE dismissed.id = '${DISMISSED_PREFIX}' || item.kind || ':' || item.key
  )
  ORDER BY item.at DESC
  LIMIT 200
`;

/** One row per note and stage, so a failed import and its stuck transcript read as one problem. */
export function dedupeRecoveryItems(items: RecoveryItem[]): RecoveryItem[] {
  const seen = new Set<string>();
  return items.filter((item) => {
    const key = `${item.session_id}:${item.stage}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

export function useRecoveryItems() {
  return useQuery({
    queryKey: RECOVERY_QUERY_KEY,
    queryFn: async () =>
      dedupeRecoveryItems(
        await liveQueryClient.execute<RecoveryItem>(RECOVERY_SQL, []),
      ),
    refetchInterval: 30_000,
  });
}

async function dismiss(item: RecoveryItem) {
  await executeTransaction([
    {
      sql: `INSERT INTO app_settings (id, value_json, updated_at)
        VALUES (?, ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
        ON CONFLICT(id) DO UPDATE SET value_json = excluded.value_json,
          updated_at = excluded.updated_at`,
      params: [
        `${DISMISSED_PREFIX}${item.kind}:${item.key}`,
        JSON.stringify(item.at),
      ],
    },
    // A dismissed summary stops being retried in the background.
    ...(item.kind === "summary"
      ? [
          {
            sql: "DELETE FROM app_settings WHERE id = ?",
            params: [`${PENDING_SUMMARY_PREFIX}${item.session_id}`],
          },
        ]
      : []),
  ]);
}

export function SettingsRecovery() {
  const { data: items = [], isLoading, error } = useRecoveryItems();

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-col gap-2">
        <SettingsPageTitle title={<Trans>Recovery</Trans>} />
        <p className="text-muted-foreground text-sm">
          <Trans>
            Transcriptions and summaries that failed or stopped making progress.
            Try them again, or dismiss the ones you don't need.
          </Trans>
        </p>
      </div>
      {error ? (
        <p role="alert" className="text-danger text-sm">
          <Trans>Could not load the list</Trans>
        </p>
      ) : !isLoading && items.length === 0 ? (
        <p className="text-muted-foreground text-sm">
          <Trans>Nothing needs your attention.</Trans>
        </p>
      ) : (
        <ul className="flex flex-col divide-y">
          {items.map((item) => (
            <RecoveryRow key={`${item.kind}:${item.key}`} item={item} />
          ))}
        </ul>
      )}
    </div>
  );
}

function RecoveryRow({ item }: { item: RecoveryItem }) {
  const { t, i18n } = useLingui();
  const queryClient = useQueryClient();
  const openNew = useTabs((state) => state.openNew);
  const regenerateTranscript = useRegenerateTranscript(item.session_id);
  const busy = useListener(
    (state) =>
      state.live.sessionId === item.session_id ||
      Boolean(
        state.batch[item.session_id] && !state.batch[item.session_id]?.error,
      ),
  );
  const refresh = () =>
    queryClient.invalidateQueries({ queryKey: RECOVERY_QUERY_KEY });
  const retry = useMutation({
    mutationFn: async () => {
      if (item.stage === "transcript") {
        await regenerateTranscript();
      } else {
        const enhancer = getEnhancerService();
        if (!enhancer) throw new Error("enhancer_unavailable");
        // Asked for here, so it runs even while automatic summaries are off.
        await enhancer.requestAutoEnhance(item.session_id, "regenerate", {
          manual: true,
        });
      }
      // The retry has started and is tracked by the note itself from here on.
      if (item.kind === "import") await dismiss(item);
    },
    onSettled: refresh,
  });
  const dismissal = useMutation({
    mutationFn: () => dismiss(item),
    onSettled: refresh,
  });
  const title = item.title.trim() || t`Untitled`;
  const date = new Date(item.at);

  return (
    <li className="flex items-center justify-between gap-4 py-3">
      <div className="min-w-0 flex-1">
        <button
          type="button"
          className="max-w-full truncate text-left text-sm font-medium hover:underline"
          onClick={() => openNew({ type: "sessions", id: item.session_id })}
        >
          {title}
        </button>
        <p className="text-muted-foreground text-xs">
          {item.kind === "import" ? (
            item.stage === "summary" ? (
              <Trans>Imported recording: the summary failed</Trans>
            ) : (
              <Trans>Imported recording: the transcription failed</Trans>
            )
          ) : item.stage === "summary" ? (
            <Trans>The summary is not finished</Trans>
          ) : (
            <Trans>The transcription is not finished</Trans>
          )}
          {!Number.isNaN(date.getTime()) &&
            ` · ${i18n.date(date, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" })}`}
        </p>
        {(retry.error || dismissal.error) && (
          <p role="alert" className="text-danger text-xs">
            <Trans>That didn't work. Open the note to check it.</Trans>
          </p>
        )}
      </div>
      <div className="flex shrink-0 gap-2">
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={busy || retry.isPending || dismissal.isPending}
          onClick={() => retry.mutate()}
        >
          {busy ? <Trans>Working…</Trans> : <Trans>Try again</Trans>}
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          disabled={retry.isPending || dismissal.isPending}
          onClick={() => dismissal.mutate()}
        >
          <Trans>Dismiss</Trans>
        </Button>
      </div>
    </li>
  );
}
