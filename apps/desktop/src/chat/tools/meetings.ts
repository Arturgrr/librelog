import { tool } from "ai";
import { z } from "zod";

import {
  getMeeting,
  getMeetingTranscript,
  type GetMeetingTranscriptInput,
  getRecurringMeetingHistory,
  listMeetings,
  type TranscriptPage,
} from "@anlg/plugin-db";
import { commands as transcriptionCommands } from "@anlg/plugin-transcription";

import { formatCitationTime } from "~/session/citations/markers";

const listLimitSchema = z
  .number()
  .int()
  .min(1)
  .max(200)
  .optional()
  .describe("Maximum results; defaults to 20 and is capped at 200");

const offsetSchema = z
  .number()
  .int()
  .min(0)
  .optional()
  .describe("Number of results to skip; defaults to 0");

const historyLimitSchema = z
  .number()
  .int()
  .min(1)
  .max(200)
  .optional()
  .describe("Maximum meetings; defaults to 20 and is capped at 200");

const historyOffsetSchema = z
  .number()
  .int()
  .min(0)
  .optional()
  .describe("Number of meetings to skip; defaults to 0");

export const buildListMeetingsTool = () =>
  tool({
    description:
      "List recent Librelog meetings with pagination metadata. Use query to narrow by title or meeting id and folder_path to scope to a folder and its subfolders, then pass next_offset as offset to continue.",
    inputSchema: z.object({
      query: z
        .string()
        .optional()
        .describe("Case-insensitive title or meeting id substring"),
      series_id: z.string().optional().describe("Exact recurring series id"),
      folder_path: z
        .string()
        .optional()
        .describe(
          "Folder path from list_folders, such as Projects/Launch; includes meetings in its subfolders",
        ),
      limit: listLimitSchema,
      offset: offsetSchema,
    }),
    execute: listMeetings,
  });

export const buildGetMeetingTool = () =>
  tool({
    description:
      "Get one Librelog meeting with its canonical note, summaries, participants, action items, chapters (topics with a start offset in milliseconds), and highlights (transcript moments the user marked, with their comments). Use get_meeting_transcript separately for transcript words.",
    inputSchema: z.object({
      meeting_id: z.string().describe("Librelog meeting id"),
    }),
    execute: getMeeting,
  });

export const buildGetMeetingTranscriptTool = () =>
  tool({
    description:
      "Get a bounded page of transcript words and readable text for an Librelog meeting. Pass pagination.next_offset as offset to continue.",
    inputSchema: z.object({
      meeting_id: z.string().describe("Librelog meeting id"),
      offset: z
        .number()
        .int()
        .min(0)
        .optional()
        .describe("Word offset; defaults to 0"),
      limit: z
        .number()
        .int()
        .min(1)
        .max(500)
        .optional()
        .describe("Maximum words; defaults to 200 and is capped at 500"),
    }),
    execute: getCitableMeetingTranscript,
  });

/**
 * The shared page as timestamped speaker lines, so the chat can cite
 * `[m:<meeting id>@<mm:ss>]`. Falls back to the plain page when the words
 * cannot be placed on the rendered transcript.
 */
export async function getCitableMeetingTranscript(
  input: GetMeetingTranscriptInput,
): Promise<
  | TranscriptPage
  | (Omit<TranscriptPage, "words" | "text"> & { lines: string[] })
> {
  const page = await getMeetingTranscript(input);
  const wordIds = new Set(
    page.words.flatMap((word) => {
      const id = (word as { id?: unknown } | null)?.id;
      return typeof id === "string" ? [id] : [];
    }),
  );
  if (wordIds.size === 0) return page;

  const rendered = await transcriptionCommands.renderSessionTranscript({
    session_id: page.meeting_id,
    self_human_id: null,
  });
  if (rendered.status === "error" || !rendered.data) return page;

  const lines = rendered.data.segments
    .filter((segment) =>
      segment.words.some((word) => word.id && wordIds.has(word.id)),
    )
    .map(
      (segment) =>
        `[${formatCitationTime(segment.start_ms)}] ${segment.speaker_label}: ${segment.text}`,
    );
  if (lines.length === 0) return page;

  return {
    meeting_id: page.meeting_id,
    lines,
    pagination: page.pagination,
  };
}

export const buildGetRecurringMeetingHistoryTool = () =>
  tool({
    description:
      "List meetings in the same recurring series as the supplied meeting, newest first, with pagination metadata.",
    inputSchema: z.object({
      meeting_id: z
        .string()
        .describe("A meeting id used to resolve its recurring series"),
      limit: historyLimitSchema,
      offset: historyOffsetSchema,
    }),
    execute: getRecurringMeetingHistory,
  });
