import { tool } from "ai";
import { z } from "zod";

import type { Replacement } from "@anlg/plugin-dictation";

import { liveQueryClient } from "~/db";
import { applySessionContentCorrections } from "~/session/content-mutations";
import { addEntries } from "~/settings/dictionary";
import { MAX_REPLACEMENTS } from "~/settings/dictionary/csv";
import {
  getStoredSettingValues,
  setSettingValues,
  updateSettingValue,
} from "~/settings/queries";
import { resolveDictionaryEntries } from "~/shared/config";
import { dictionaryEntriesSettings } from "~/stt/keywords";

const MAX_TEXT = 2_000;

type DictationRow = {
  id: string;
  created_at: string;
  app: string | null;
  final_text: string;
};

export const buildSearchDictationsTool = () =>
  tool({
    description:
      "Search the user's dictation history: text they dictated into other apps. Use it when they ask about something they dictated, wrote by voice, or said to an app.",
    inputSchema: z.object({
      query: z
        .string()
        .optional()
        .describe(
          "Words the dictation contains; leave out to list recent ones",
        ),
      since: z
        .string()
        .optional()
        .describe("Only dictations from this ISO date or time onward"),
      until: z
        .string()
        .optional()
        .describe("Only dictations before this ISO date or time"),
      limit: z.number().int().min(1).max(50).optional(),
    }),
    execute: async (params: {
      query?: string;
      since?: string;
      until?: string;
      limit?: number;
    }) => {
      const words = (params.query ?? "")
        .split(/\s+/)
        .map((word) => word.trim())
        .filter(Boolean)
        .slice(0, 8);
      const where = ["final_text <> ''"];
      const args: string[] = [];
      for (const word of words) {
        where.push(
          "(final_text LIKE ? ESCAPE '\\' OR raw_text LIKE ? ESCAPE '\\')",
        );
        const pattern = `%${word.replace(/[\\%_]/g, (char) => `\\${char}`)}%`;
        args.push(pattern, pattern);
      }
      if (params.since) {
        where.push("created_at >= ?");
        args.push(params.since);
      }
      if (params.until) {
        where.push("created_at < ?");
        args.push(params.until);
      }
      const rows = await liveQueryClient.execute<DictationRow>(
        `SELECT id, created_at, target_app_name AS app, final_text
         FROM dictation_history
         WHERE ${where.join(" AND ")}
         ORDER BY created_at DESC
         LIMIT ${params.limit ?? 20}`,
        args,
      );
      return {
        results: rows.map((row) => ({
          id: row.id,
          date: row.created_at,
          app: row.app ?? null,
          text:
            row.final_text.length > MAX_TEXT
              ? `${row.final_text.slice(0, MAX_TEXT)}…`
              : row.final_text,
        })),
      };
    },
  });

export const buildAddDictionaryTermsTool = () =>
  tool({
    description:
      "Add terms (names, products, jargon) to the user's Dictionary so dictation and transcription spell them right, optionally with spellings they are misheard as. Only call this when the user asks to add or teach a word.",
    inputSchema: z.object({
      terms: z.array(z.string().min(1).max(100)).min(1).max(20),
      misheard_as: z
        .array(z.string().min(1).max(100))
        .max(16)
        .optional()
        .describe("Wrong spellings to fix, only when adding a single term"),
    }),
    execute: async (params: { terms: string[]; misheard_as?: string[] }) => {
      const stored = await getStoredSettingValues();
      const entries = resolveDictionaryEntries(stored);
      const next = addEntries(
        entries,
        params.terms.join(", "),
        params.terms.length === 1 ? (params.misheard_as ?? []).join(", ") : "",
      );
      await setSettingValues(dictionaryEntriesSettings(next));
      return { added: next.length - entries.length, total: next.length };
    },
  });

export const buildAddReplacementTool = () =>
  tool({
    description:
      "Add a dictation replacement: whenever the user says `from`, dictation writes `to`. Only call this when the user asks for a replacement or shortcut phrase.",
    inputSchema: z.object({
      from: z.string().min(1).max(100),
      to: z.string().min(1).max(2_000),
    }),
    execute: async (params: { from: string; to: string }) => {
      const from = params.from.trim();
      const to = params.to.trim();
      let replaced = false;
      await updateSettingValue(
        "personalization_dictionary_replacements",
        (current) => {
          const list = parseReplacements(current);
          const index = list.findIndex(
            (entry) =>
              entry.from.toLocaleLowerCase() === from.toLocaleLowerCase(),
          );
          replaced = index >= 0;
          if (!replaced && list.length >= MAX_REPLACEMENTS) {
            throw new Error(
              `The replacements list is full (${MAX_REPLACEMENTS}).`,
            );
          }
          const next =
            index >= 0
              ? list.map((entry, i) => (i === index ? { from, to } : entry))
              : [...list, { from, to }];
          return JSON.stringify(next);
        },
      );
      return { from, to, replaced };
    },
  });

function parseReplacements(value: unknown): Replacement[] {
  try {
    const parsed = typeof value === "string" ? JSON.parse(value) : value;
    return Array.isArray(parsed)
      ? parsed.filter(
          (entry): entry is Replacement =>
            typeof entry?.from === "string" && typeof entry?.to === "string",
        )
      : [];
  } catch {
    return [];
  }
}

export const buildRenameMeetingTool = () =>
  tool({
    description:
      "Rename a meeting or note. Resolve the meeting_id with list_meetings or search_meetings first, or use the current meeting's id. Only call this when the user asks to rename or retitle a meeting.",
    inputSchema: z.object({
      meeting_id: z.string().min(1),
      title: z.string().min(1).max(200),
    }),
    execute: async (params: { meeting_id: string; title: string }) => {
      const [session] = await liveQueryClient.execute<{ title: string }>(
        "SELECT title FROM sessions WHERE id = ? AND deleted_at IS NULL",
        [params.meeting_id],
      );
      if (!session) {
        return { status: "not_found" as const, meeting_id: params.meeting_id };
      }
      const title = params.title.trim();
      await applySessionContentCorrections({
        sessionId: params.meeting_id,
        summaries: [],
        transcripts: [],
        title: { currentTitle: session.title, nextTitle: title },
      });
      return {
        status: "renamed" as const,
        meeting_id: params.meeting_id,
        previous_title: session.title,
        title,
      };
    },
  });
