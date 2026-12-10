import { tool } from "ai";
import { z } from "zod";

import type { SemanticSearchResult } from "@anlg/plugin-semantic-search";

import { resolveFolderPaths, type ToolCallOptions } from "./current-session";
import type { ToolDependencies } from "./types";

import { isSemanticSearchEnabled, searchByMeaning } from "~/search/semantic";

export type SemanticSearchToolOutput = {
  status: "ok" | "unavailable";
  message?: string;
  indexed_meetings?: number;
  total_meetings?: number;
  results: Array<{
    meeting_id: string;
    title: string;
    date: string;
    folder_path: string | null;
    score: number;
    passages: Array<{
      source: string;
      start_ms: number | null;
      excerpt: string;
    }>;
  }>;
};

function toResult(
  meeting: SemanticSearchResult,
): SemanticSearchToolOutput["results"][number] {
  return {
    meeting_id: meeting.id,
    title: meeting.title,
    date: meeting.started_at || meeting.created_at,
    folder_path: meeting.folder_path ?? null,
    score: meeting.score,
    passages: meeting.passages.map((passage) => ({
      source: passage.source,
      start_ms: passage.start_ms ?? null,
      excerpt: passage.excerpt,
    })),
  };
}

export const buildSemanticSearchTool = (deps: ToolDependencies) =>
  tool({
    description: `
Find meetings by meaning: what was discussed, even when the notes, summaries or transcripts use other words or another language.
Use this when search_meetings finds nothing, or for questions about a topic, idea or decision rather than exact words.
Returns meetings with their closest passages; transcript passages carry start_ms, the time in the transcript.
Sensitive meetings are never included. If the user has not turned on search by meaning, use search_meetings instead.
`.trim(),
    inputSchema: z.object({
      query: z
        .string()
        .min(1)
        .describe("What to look for, in any words or language"),
      from: z.string().optional().describe("Earliest meeting date, YYYY-MM-DD"),
      to: z
        .string()
        .optional()
        .describe(
          "Latest meeting date, YYYY-MM-DD (the whole day is included)",
        ),
      limit: z
        .number()
        .int()
        .min(1)
        .max(10)
        .optional()
        .describe("Maximum number of meetings to return"),
    }),
    execute: async (
      params: { query: string; from?: string; to?: string; limit?: number },
      options?: ToolCallOptions,
    ): Promise<SemanticSearchToolOutput> => {
      if (!(await isSemanticSearchEnabled())) {
        return {
          status: "unavailable",
          message:
            "Search by meaning is off. It can be turned on in Settings > Assistant.",
          results: [],
        };
      }

      const limit = params.limit ?? 5;
      const folderPaths = resolveFolderPaths(deps, options);
      const scopes = folderPaths.length > 0 ? folderPaths : [null];
      try {
        const pages = await Promise.all(
          scopes.map((folder_path) =>
            searchByMeaning({
              query: params.query,
              from: params.from ?? null,
              to: params.to ?? null,
              folder_path,
              limit,
            }),
          ),
        );
        const seen = new Set<string>();
        const results = pages
          .flatMap((page) => page.meetings)
          .sort((a, b) => b.score - a.score)
          .filter((meeting) => {
            if (seen.has(meeting.id)) return false;
            seen.add(meeting.id);
            return true;
          })
          .slice(0, limit)
          .map(toResult);
        const index = pages[0]!.index;
        return {
          status: "ok",
          indexed_meetings: index.indexed_meetings,
          total_meetings: index.total_meetings,
          results,
        };
      } catch (error) {
        return {
          status: "unavailable",
          message: error instanceof Error ? error.message : String(error),
          results: [],
        };
      }
    },
  });
