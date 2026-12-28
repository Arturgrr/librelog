import { t } from "@lingui/core/macro";

import { commands as dictation } from "@anlg/plugin-dictation";

import { executeTransaction, liveQueryClient } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue } from "~/shared/config";

export const DICTATION_HISTORY_RETENTIONS = [
  "off",
  "day",
  "week",
  "month",
  "forever",
] as const;

export type DictationHistoryRetention =
  (typeof DICTATION_HISTORY_RETENTIONS)[number];

export type DictationVersion = {
  rawText: string;
  finalText: string;
  provider: string | null;
  model: string | null;
  language: string | null;
  createdAt: string;
};

export type DictationEntry = {
  id: string;
  createdAt: string;
  durationMs: number;
  targetAppName: string | null;
  targetAppId: string | null;
  provider: string | null;
  model: string | null;
  language: string | null;
  rawText: string;
  finalText: string;
  inserted: boolean;
  audioPath: string | null;
  transcribedAt: string | null;
  versions: DictationVersion[];
  /** Dictated without processing: typed as heard. */
  raw: boolean;
  /** Cancelled, and kept with its audio to transcribe later. */
  cancelled: boolean;
  /** Kept past the history's retention and size limit. */
  pinned: boolean;
  /** How long transcribing and processing took, when measured. */
  transcribeMs: number | null;
  refineMs: number | null;
};

export type DictationRow = {
  id: string;
  created_at: string;
  duration_ms: number;
  target_app_name: string | null;
  target_app_id: string | null;
  provider: string | null;
  model: string | null;
  language: string | null;
  raw_text: string;
  final_text: string;
  inserted: number | boolean;
  audio_path: string | null;
  transcribed_at: string | null;
  versions_json: string;
  kind: string | null;
  pinned?: number | boolean | null;
  transcribe_ms?: number | null;
  refine_ms?: number | null;
};

export const DICTATION_COLUMNS = `id, created_at, duration_ms, target_app_name,
  target_app_id, provider, model, language, raw_text, final_text, inserted,
  audio_path, transcribed_at, versions_json, kind, pinned, transcribe_ms,
  refine_ms`;

// Every history write, and the reads that must see them, run in this order.
const WRITES = "dictation-history";
const MAX_VERSIONS = 5;
const DAY_MS = 24 * 60 * 60 * 1000;
const RETENTION_MS: Partial<Record<DictationHistoryRetention, number>> = {
  day: DAY_MS,
  week: 7 * DAY_MS,
  month: 30 * DAY_MS,
};
/** How long kept audio stays: as long as its entry, or less. */
export const DICTATION_AUDIO_RETENTIONS = [
  "history",
  "day",
  "week",
  "month",
] as const;
export type DictationAudioRetention =
  (typeof DICTATION_AUDIO_RETENTIONS)[number];
export const DICTATION_AUDIO_MAX_GB = [0, 0.5, 1, 2, 5, 10] as const;
const GB = 1024 ** 3;

export function normalizeAudioRetention(
  value: unknown,
): DictationAudioRetention {
  return (
    DICTATION_AUDIO_RETENTIONS.find((option) => option === value) ?? "history"
  );
}

/** Entries created before this lose their audio; null keeps it with them. */
export function audioRetentionCutoff(
  retention: DictationAudioRetention,
  now = Date.now(),
) {
  return retention === "history" ? null : retentionCutoff(retention, now);
}

const AUDIO_FILE_NAME = /^[A-Za-z0-9-]{1,64}\.wav$/u;
// A dictation that could not be transcribed is kept this long, with its
// audio, so it can be retried.
const FAILED_RETENTION_MS = DAY_MS;
const HAS_TEXT = "(raw_text <> '' OR final_text <> '')";

export function normalizeRetention(value: unknown): DictationHistoryRetention {
  return (
    DICTATION_HISTORY_RETENTIONS.find((option) => option === value) ?? "week"
  );
}

/** Entries created before this are expired; null keeps every entry. */
export function retentionCutoff(
  retention: DictationHistoryRetention,
  now = Date.now(),
) {
  const age = RETENTION_MS[retention];
  return age === undefined ? null : new Date(now - age).toISOString();
}

async function loadSettings() {
  const stored = await getStoredSettingValues();
  return {
    maxCount: Math.max(
      0,
      Math.floor(
        Number(resolveConfigValue("dictation_history_max_count", stored)) || 0,
      ),
    ),
    retention: normalizeRetention(
      resolveConfigValue("dictation_history_retention", stored),
    ),
    keepAudio: resolveConfigValue("dictation_history_keep_audio", stored),
    audioRetention: normalizeAudioRetention(
      resolveConfigValue("dictation_audio_retention", stored),
    ),
    audioMaxBytes:
      Math.max(
        0,
        Number(resolveConfigValue("dictation_audio_max_gb", stored)) || 0,
      ) * GB,
    excludedApps: resolveConfigValue("dictation_history_excluded_apps", stored),
    privacy: resolveConfigValue("privacy_mode", stored),
  };
}

/** An app's name or id as the dictation plugin compares them. */
function appKey(name: string) {
  return name
    .trim()
    .toLowerCase()
    .replace(/\.(app|exe|desktop)$/u, "");
}

/** Whether `app` is listed in `excluded` by its name or bundle id (executable elsewhere). */
function isExcludedApp(
  app: { name: string; id: string | null } | null,
  excluded: string[],
) {
  if (!app) return false;
  const names = [app.name, app.id ?? ""].map(appKey);
  return excluded
    .map(appKey)
    .some((listed) => listed !== "" && names.includes(listed));
}

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

function isoOrNow(value: string) {
  const time = new Date(value).getTime();
  return new Date(Number.isNaN(time) ? Date.now() : time).toISOString();
}

/** Whether `entry` is a dictation that could not be transcribed, kept to retry. */
export function isFailedDictation(entry: DictationEntry) {
  return !entry.rawText.trim() && !entry.finalText.trim();
}

/**
 * Saves a dictation, unless history is off or its app is one whose
 * dictations are never saved. One without text failed to transcribe, or was
 * `cancelled` and kept: it is saved only with its audio, for a day, to
 * transcribe it later. With
 * keep-audio on, or for a failed dictation, the recorder's temporary WAV
 * moves into the history; then `audioKept` is true and the caller must not
 * discard it. Rejects only when nothing was saved and the temporary WAV is
 * untouched.
 */
export function recordDictation(entry: {
  id: string;
  createdAt: string;
  durationMs: number;
  targetApp: { name: string; id: string | null } | null;
  provider: string | null;
  model: string | null;
  language: string | null;
  rawText: string;
  finalText: string;
  inserted: boolean;
  audioPath: string | null;
  raw?: boolean;
  cancelled?: boolean;
  transcribeMs?: number | null;
  refineMs?: number | null;
}): Promise<{ audioKept: boolean }> {
  return enqueueDatabaseWrite(WRITES, async () => {
    const failed =
      entry.cancelled || (!entry.rawText.trim() && !entry.finalText.trim());
    if (failed && !entry.audioPath) return { audioKept: false };
    const { retention, keepAudio, excludedApps, privacy } =
      await loadSettings();
    if (retention === "off" || privacy) return { audioKept: false };
    if (isExcludedApp(entry.targetApp, excludedApps))
      return { audioKept: false };

    await executeTransaction([
      {
        sql: `INSERT INTO dictation_history (
          id, created_at, duration_ms, target_app_name, target_app_id,
          provider, model, language, raw_text, final_text, inserted, kind,
          transcribe_ms, refine_ms
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
        params: [
          entry.id,
          isoOrNow(entry.createdAt),
          Number.isFinite(entry.durationMs)
            ? Math.max(0, Math.round(entry.durationMs))
            : 0,
          entry.targetApp?.name ?? null,
          entry.targetApp?.id ?? null,
          entry.provider,
          entry.model,
          entry.language,
          failed ? "" : entry.rawText,
          failed ? "" : entry.finalText,
          entry.inserted ? 1 : 0,
          entry.cancelled ? "cancelled" : entry.raw ? "raw" : "dictation",
          wholeMs(entry.transcribeMs),
          wholeMs(entry.refineMs),
        ],
      },
    ]);
    if (!(keepAudio || failed) || !entry.audioPath) return { audioKept: false };

    let kept: string;
    try {
      kept = unwrap(
        await dictation.keepHistoryAudio(entry.id, entry.audioPath),
      );
    } catch (error) {
      console.error("[dictation-history] audio was not kept", error);
      if (failed) {
        await executeTransaction([
          {
            sql: "DELETE FROM dictation_history WHERE id = ?",
            params: [entry.id],
          },
        ]);
      }
      return { audioKept: false };
    }
    try {
      await executeTransaction([
        {
          sql: "UPDATE dictation_history SET audio_path = ? WHERE id = ?",
          params: [kept, entry.id],
        },
      ]);
    } catch (error) {
      // The next purge deletes the unlinked file.
      console.error("[dictation-history] audio was not linked", error);
    }
    return { audioKept: true };
  });
}

/**
 * The newest dictations' current texts, newest first, while history is on.
 * A voice edit that failed has only its spoken instruction, as raw text,
 * and is skipped, as is a dictation that failed to transcribe.
 */
export function recentDictations(
  limit: number,
): Promise<{ id: string; text: string; rawText: string }[]> {
  return enqueueDatabaseWrite(WRITES, async () => {
    const { retention } = await loadSettings();
    if (retention === "off") return [];
    const query = recentDictationsQuery(retentionCutoff(retention), limit);
    return mapRecentDictations(
      await liveQueryClient.execute<RecentDictationRow>(
        query.sql,
        query.params,
      ),
    );
  });
}

/**
 * The current texts of the newest dictations made since `sinceMs`, oldest
 * first, while history is on.
 */
export function dictationsSince(
  sinceMs: number,
  limit: number,
): Promise<string[]> {
  return enqueueDatabaseWrite(WRITES, async () => {
    const { retention } = await loadSettings();
    if (retention === "off") return [];
    const since = new Date(sinceMs).toISOString();
    const expired = retentionCutoff(retention);
    const query = recentDictationsQuery(
      expired && expired > since ? expired : since,
      limit,
    );
    const rows = await liveQueryClient.execute<RecentDictationRow>(
      query.sql,
      query.params,
    );
    return mapRecentDictations(rows)
      .map((entry) => entry.text)
      .reverse();
  });
}

/** The newest dictation's current text and what was heard, while history is on. */
export async function latestDictation(): Promise<{
  id: string;
  text: string;
  rawText: string;
} | null> {
  const [latest] = await recentDictations(1);
  return latest ?? null;
}

export type RecentDictationRow = {
  id: string;
  raw_text: string;
  final_text: string;
};

/** What `recentDictations` reads, for a live query of the same entries. */
export function recentDictationsQuery(cutoff: string | null, limit: number) {
  return {
    sql: `SELECT id, raw_text, final_text FROM dictation_history
      WHERE created_at >= ? AND final_text <> ''
      ORDER BY created_at DESC, id DESC
      LIMIT ?`,
    params: [cutoff ?? "", limit],
  };
}

export function mapRecentDictations(rows: RecentDictationRow[]) {
  return rows.map((row) => ({
    id: row.id,
    text: row.final_text.trim() ? row.final_text : row.raw_text,
    rawText: row.raw_text,
  }));
}

/**
 * Deletes entries older than the retention allows, with their audio, and
 * any kept audio no entry refers to, then the oldest past the size limit.
 * Pinned entries never expire. Off and Forever expire nothing, but a
 * dictation that failed to transcribe always expires after a day.
 */
export function purgeExpiredDictations(now = Date.now()): Promise<void> {
  return enqueueDatabaseWrite(WRITES, async () => {
    const { retention, maxCount } = await loadSettings();
    const cutoff = retentionCutoff(retention, now);
    await executeTransaction([
      ...(cutoff
        ? [
            {
              sql: "DELETE FROM dictation_history WHERE created_at < ? AND pinned = 0",
              params: [cutoff],
            },
          ]
        : []),
      ...(maxCount > 0 && retention !== "off"
        ? [
            {
              sql: `DELETE FROM dictation_history
                WHERE pinned = 0 AND id NOT IN (
                  SELECT id FROM dictation_history
                  WHERE pinned = 0
                  ORDER BY created_at DESC, id DESC
                  LIMIT ?
                )`,
              params: [maxCount],
            },
          ]
        : []),
      {
        sql: `DELETE FROM dictation_history
          WHERE NOT ${HAS_TEXT} AND created_at < ?`,
        params: [new Date(now - FAILED_RETENTION_MS).toISOString()],
      },
    ]);
    await limitAudio(now);
    await pruneAudio();
  });
}

/**
 * Lets go of kept audio older than its own retention, then of the oldest
 * past the size limit; the text stays. Pinned dictations keep theirs, and a
 * dictation that failed keeps its audio to be transcribed again.
 */
async function limitAudio(now: number) {
  const { audioRetention, audioMaxBytes } = await loadSettings();
  const cutoff = audioRetentionCutoff(audioRetention, now);
  if (cutoff)
    await executeTransaction([
      {
        sql: `UPDATE dictation_history SET audio_path = NULL
          WHERE audio_path IS NOT NULL AND pinned = 0 AND ${HAS_TEXT}
            AND created_at < ?`,
        params: [cutoff],
      },
    ]);
  if (audioMaxBytes <= 0) return;
  const rows = await liveQueryClient.execute<{ audio_path: string }>(
    `SELECT audio_path FROM dictation_history
      WHERE audio_path IS NOT NULL AND pinned = 0 AND ${HAS_TEXT}
      ORDER BY created_at DESC, id DESC`,
  );
  const names = rows
    .map((row) => row.audio_path)
    .filter((name) => AUDIO_FILE_NAME.test(name));
  const over = unwrap(
    await dictation.historyAudioOverLimit(names, audioMaxBytes),
  );
  if (over.length === 0) return;
  await executeTransaction([
    {
      sql: `UPDATE dictation_history SET audio_path = NULL
        WHERE audio_path IN (${over.map(() => "?").join(", ")})`,
      params: over,
    },
  ]);
}

/**
 * Deletes the entries, then their kept audio. Audio that can't be deleted
 * now is left for the next purge, which removes audio no entry refers to,
 * so an entry never outlives its audio.
 */
export function deleteDictations(ids: string[]): Promise<void> {
  return enqueueDatabaseWrite(WRITES, async () => {
    if (ids.length === 0) return;
    const placeholders = ids.map(() => "?").join(", ");
    const rows = await liveQueryClient.execute<{ audio_path: string | null }>(
      `SELECT audio_path FROM dictation_history WHERE id IN (${placeholders})`,
      ids,
    );
    const audio = rows.flatMap((row) =>
      row.audio_path && AUDIO_FILE_NAME.test(row.audio_path)
        ? [row.audio_path]
        : [],
    );
    await executeTransaction([
      {
        sql: `DELETE FROM dictation_history WHERE id IN (${placeholders})`,
        params: ids,
      },
    ]);
    if (audio.length === 0) return;
    try {
      unwrap(await dictation.deleteHistoryAudio(audio));
    } catch (error) {
      console.error("[dictation-history] audio was not deleted", error);
    }
  });
}

export function clearDictations(): Promise<void> {
  return enqueueDatabaseWrite(WRITES, async () => {
    await executeTransaction([
      { sql: "DELETE FROM dictation_history", params: [] },
    ]);
    try {
      unwrap(await dictation.pruneHistoryAudio([]));
    } catch (error) {
      console.error("[dictation-history] audio was not deleted", error);
    }
  });
}

/**
 * Makes `transcript` the entry's text; the text it replaces becomes the
 * newest version. A failed dictation recovered this way has no text to keep,
 * and keeps its audio only as keep-audio says.
 */
export async function replaceDictationText(
  id: string,
  transcript: {
    text: string;
    provider: string | null;
    model: string | null;
    language: string | null;
  },
): Promise<void> {
  const recovered = { audio: null as string | null };
  await updateTexts(id, (entry) => {
    const failed = isFailedDictation(entry);
    if (failed) recovered.audio = entry.audioPath;
    const versions = failed
      ? entry.versions
      : [current(entry), ...entry.versions];
    return adopt(
      { ...entry, versions },
      {
        rawText: transcript.text,
        finalText: transcript.text,
        provider: transcript.provider,
        model: transcript.model,
        language: transcript.language,
        createdAt: new Date().toISOString(),
      },
    );
  });
  const audio = recovered.audio;
  if (audio) await releaseRecoveredAudio(id, audio);
}

function releaseRecoveredAudio(id: string, audio: string): Promise<void> {
  return enqueueDatabaseWrite(WRITES, async () => {
    if ((await loadSettings()).keepAudio) return;
    await executeTransaction([
      {
        sql: `UPDATE dictation_history SET audio_path = NULL
          WHERE id = ? AND audio_path = ?`,
        params: [id, audio],
      },
    ]);
    if (AUDIO_FILE_NAME.test(audio)) {
      unwrap(await dictation.deleteHistoryAudio([audio]));
    }
  });
}

/**
 * Makes `finalText`, the entry's transcript processed again, its final text;
 * the text it replaces becomes the newest version.
 */
export function replaceDictationFinalText(
  id: string,
  finalText: string,
): Promise<void> {
  return updateTexts(id, (entry) =>
    adopt(
      { ...entry, versions: [current(entry), ...entry.versions] },
      { ...current(entry), finalText, createdAt: new Date().toISOString() },
    ),
  );
}

/** Swaps version `index` with the entry's current text. */
export function restoreDictationVersion(
  id: string,
  index: number,
): Promise<void> {
  return updateTexts(id, (entry) => {
    const version = entry.versions[index];
    if (!version) throw new Error(t`This version is no longer available.`);
    const versions = [
      current(entry),
      ...entry.versions.filter((_, position) => position !== index),
    ];
    return adopt({ ...entry, versions }, version);
  });
}

function updateTexts(
  id: string,
  update: (entry: DictationEntry) => DictationEntry,
): Promise<void> {
  return enqueueDatabaseWrite(WRITES, async () => {
    const [row] = await liveQueryClient.execute<DictationRow>(
      `SELECT ${DICTATION_COLUMNS} FROM dictation_history WHERE id = ?`,
      [id],
    );
    if (!row) {
      throw new Error(t`This dictation is no longer in your history.`);
    }
    const next = update(mapDictationRow(row));
    await executeTransaction([
      {
        sql: `UPDATE dictation_history SET
          raw_text = ?, final_text = ?, provider = ?, model = ?, language = ?,
          transcribed_at = ?, versions_json = ?
        WHERE id = ?`,
        params: [
          next.rawText,
          next.finalText,
          next.provider,
          next.model,
          next.language,
          next.transcribedAt,
          JSON.stringify(
            next.versions.slice(0, MAX_VERSIONS).map((version) => ({
              raw_text: version.rawText,
              final_text: version.finalText,
              provider: version.provider,
              model: version.model,
              language: version.language,
              created_at: version.createdAt,
            })),
          ),
          id,
        ],
      },
    ]);
  });
}

function current(entry: DictationEntry): DictationVersion {
  return {
    rawText: entry.rawText,
    finalText: entry.finalText,
    provider: entry.provider,
    model: entry.model,
    language: entry.language,
    createdAt: entry.transcribedAt ?? entry.createdAt,
  };
}

function adopt(
  entry: DictationEntry,
  version: DictationVersion,
): DictationEntry {
  return {
    ...entry,
    rawText: version.rawText,
    finalText: version.finalText,
    provider: version.provider,
    model: version.model,
    language: version.language,
    transcribedAt:
      version.createdAt === entry.createdAt ? null : version.createdAt,
  };
}

async function pruneAudio() {
  const rows = await liveQueryClient.execute<{ audio_path: string }>(
    "SELECT audio_path FROM dictation_history WHERE audio_path IS NOT NULL",
  );
  unwrap(
    await dictation.pruneHistoryAudio(
      rows
        .map((row) => row.audio_path)
        .filter((name) => AUDIO_FILE_NAME.test(name)),
    ),
  );
}

export function mapDictationRow(row: DictationRow): DictationEntry {
  return {
    id: row.id,
    createdAt: row.created_at,
    durationMs: Number(row.duration_ms) || 0,
    targetAppName: row.target_app_name,
    targetAppId: row.target_app_id,
    provider: row.provider,
    model: row.model,
    language: row.language,
    rawText: row.raw_text,
    finalText: row.final_text,
    inserted: Boolean(row.inserted),
    audioPath: row.audio_path,
    transcribedAt: row.transcribed_at,
    versions: parseVersions(row.versions_json),
    raw: row.kind === "raw",
    cancelled: row.kind === "cancelled",
    pinned: Boolean(row.pinned),
    transcribeMs: row.transcribe_ms ?? null,
    refineMs: row.refine_ms ?? null,
  };
}

function wholeMs(value: number | null | undefined): number | null {
  return typeof value === "number" && Number.isFinite(value)
    ? Math.max(0, Math.round(value))
    : null;
}

/** Pins or unpins a dictation, which keeps it past retention and the size limit. */
export function setDictationPinned(id: string, pinned: boolean): Promise<void> {
  return enqueueDatabaseWrite(WRITES, async () => {
    await executeTransaction([
      {
        sql: "UPDATE dictation_history SET pinned = ? WHERE id = ?",
        params: [pinned ? 1 : 0, id],
      },
    ]);
  });
}

function parseVersions(json: string): DictationVersion[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  const text = (value: unknown) => (typeof value === "string" ? value : null);
  return parsed.flatMap((value: Record<string, unknown> | null) => {
    const finalText = text(value?.final_text);
    if (finalText === null) return [];
    return [
      {
        rawText: text(value?.raw_text) ?? finalText,
        finalText,
        provider: text(value?.provider),
        model: text(value?.model),
        language: text(value?.language),
        createdAt: text(value?.created_at) ?? "",
      },
    ];
  });
}

export type OutsideDictation = {
  /** The same each time it is read. */
  id: string;
  /** The id an earlier version may have added it with. */
  formerId?: string | null;
  createdAt: number;
  rawText: string;
  finalText: string;
  appName: string | null;
  language: string | null;
};

export type DictationImport = {
  found: number;
  /** What would be added, newest first. */
  fresh: OutsideDictation[];
  alreadyHere: number;
  /** Older than the history keeps, so they would go again at once. */
  tooOld: number;
  /** From apps kept out of the history. */
  excluded: number;
  /** Past how many dictations the history keeps. */
  overLimit: number;
  blocked: "off" | "privacy" | null;
};

// Bundle ids, as Wispr Flow names apps on a Mac.
const APP_ID = /^[\w-]+(\.[\w-]+){2,}$/u;

function outsideApp(name: string | null) {
  return name ? { name, id: APP_ID.test(name) ? name : null } : null;
}

async function planImport(
  found: OutsideDictation[],
  now: number,
): Promise<DictationImport> {
  const { retention, maxCount, excludedApps, privacy } = await loadSettings();
  const rows = await liveQueryClient.execute<{ id: string; pinned: number }>(
    "SELECT id, pinned FROM dictation_history",
  );
  const known = new Set(rows.map((row) => row.id));
  const cutoff = retentionCutoff(retention, now);
  const oldest = cutoff ? Date.parse(cutoff) : -Infinity;
  const plan: DictationImport = {
    found: found.length,
    fresh: [],
    alreadyHere: 0,
    tooOld: 0,
    excluded: 0,
    overLimit: 0,
    blocked: privacy ? "privacy" : retention === "off" ? "off" : null,
  };
  for (const entry of [...found].sort((a, b) => b.createdAt - a.createdAt)) {
    if (known.has(entry.id) || (entry.formerId && known.has(entry.formerId)))
      plan.alreadyHere += 1;
    else if (isExcludedApp(outsideApp(entry.appName), excludedApps))
      plan.excluded += 1;
    else if (entry.createdAt < oldest) plan.tooOld += 1;
    else {
      known.add(entry.id);
      plan.fresh.push(entry);
    }
  }
  if (maxCount > 0) {
    // What is already here never makes room for what comes from outside.
    const kept = rows.filter((row) => !row.pinned).length;
    const taken = plan.fresh.splice(Math.max(0, maxCount - kept));
    plan.overLimit = taken.length;
  }
  return plan;
}

/** What importing these dictations would add, before anything is written. */
export function previewDictationImport(
  found: OutsideDictation[],
  now = Date.now(),
): Promise<DictationImport> {
  return enqueueDatabaseWrite(WRITES, () => planImport(found, now));
}

/** Adds another app's dictations that the history has room for, all or none. */
export function importDictations(
  found: OutsideDictation[],
  source: string,
  now = Date.now(),
): Promise<number> {
  return enqueueDatabaseWrite(WRITES, async () => {
    const { fresh, blocked } = await planImport(found, now);
    if (blocked || fresh.length === 0) return 0;
    await executeTransaction(
      fresh.map((entry) => {
        const app = outsideApp(entry.appName);
        return {
          // `model` tells the app that wrote it down.
          sql: `INSERT OR IGNORE INTO dictation_history (
            id, created_at, target_app_name, target_app_id, model, language,
            raw_text, final_text, inserted
          ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1)`,
          params: [
            entry.id,
            new Date(entry.createdAt).toISOString(),
            app?.name ?? null,
            app?.id ?? null,
            source,
            entry.language,
            entry.rawText,
            entry.finalText,
          ],
        };
      }),
    );
    return fresh.length;
  });
}
