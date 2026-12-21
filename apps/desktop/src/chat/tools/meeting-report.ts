import { tool } from "ai";
import { z } from "zod";

import { getMeeting, listMeetings, type Meeting } from "@anlg/plugin-db";

const DEFAULT_MEETINGS = 20;
const MAX_MEETINGS = 40;
const PAGE_SIZE = 200;
// Enough for a few months of meetings without reading the whole library.
const MAX_LISTED = 1000;
// A report reads many meetings at once; each keeps its summary's substance
// without filling the model's context.
const SUMMARY_MAX_CHARS = 3000;
const NOTE_MAX_CHARS = 1500;

const dateSchema = z
  .string()
  .regex(/^\d{4}-\d{2}-\d{2}$/u)
  .optional();

export const reviewMeetingsInputSchema = z.object({
  from: dateSchema.describe(
    "Only meetings on or after this date, YYYY-MM-DD (UTC)",
  ),
  to: dateSchema.describe(
    "Only meetings on or before this date, YYYY-MM-DD (UTC), the whole day included",
  ),
  folder_path: z
    .string()
    .optional()
    .describe("Folder path from list_folders; includes its subfolders"),
  query: z
    .string()
    .optional()
    .describe("Case-insensitive title or meeting id substring"),
  person: z
    .string()
    .optional()
    .describe("Only meetings this participant took part in, by name or email"),
  meeting_ids: z
    .array(z.string())
    .optional()
    .describe("Only these meetings, read newest first"),
  limit: z
    .number()
    .int()
    .min(1)
    .max(MAX_MEETINGS)
    .optional()
    .describe(
      `Maximum meetings; defaults to ${DEFAULT_MEETINGS} and is capped at ${MAX_MEETINGS}`,
    ),
});

type ReviewMeetingsInput = z.infer<typeof reviewMeetingsInputSchema>;

export type ReviewedMeeting = {
  meeting_id: string;
  title: string;
  date: string;
  folder_path: string | null;
  participants: string[];
  summary: string;
  action_items: Array<{
    text: string;
    assignee: string | null;
    status: string;
    due_at: string | null;
  }>;
  highlights: string[];
};

function truncate(text: string, max: number) {
  const trimmed = text.trim();
  return trimmed.length <= max ? trimmed : `${trimmed.slice(0, max)}…`;
}

function meetingDate(meeting: Pick<Meeting, "started_at" | "created_at">) {
  return (meeting.started_at || meeting.created_at).slice(0, 10);
}

function inRange(date: string, { from, to }: ReviewMeetingsInput) {
  return (!from || date >= from) && (!to || date <= to);
}

function tookPart(meeting: Meeting, person: string) {
  const wanted = person.trim().toLowerCase();
  return meeting.participants.some(
    (participant) =>
      participant.display_name.toLowerCase().includes(wanted) ||
      participant.email.toLowerCase().includes(wanted),
  );
}

export function reviewMeeting(meeting: Meeting): ReviewedMeeting {
  const names = new Map(
    meeting.participants.map((participant) => [
      participant.human_id,
      participant.display_name || participant.email,
    ]),
  );
  const summary = meeting.summaries
    .map((document) => document.markdown.trim())
    .filter(Boolean)
    .join("\n\n");
  return {
    meeting_id: meeting.id,
    title: meeting.title,
    date: meetingDate(meeting),
    folder_path: meeting.folder_path ?? null,
    participants: meeting.participants
      .map((participant) => participant.display_name || participant.email)
      .filter(Boolean),
    summary: summary
      ? truncate(summary, SUMMARY_MAX_CHARS)
      : truncate(meeting.note?.markdown ?? "", NOTE_MAX_CHARS),
    action_items: meeting.action_items.map((item) => ({
      text: item.text,
      assignee: names.get(item.assignee_human_id) || null,
      status: item.status,
      due_at: item.due_at || null,
    })),
    highlights: (meeting.highlights ?? []).map((highlight) =>
      highlight.comment
        ? `${highlight.text} — ${highlight.comment}`
        : highlight.text,
    ),
  };
}

/**
 * Reads many meetings at once, newest first, for a report across them. It
 * lists by date first and only opens the meetings in range, since opening one
 * reads all of its documents.
 */
export async function reviewMeetings(input: ReviewMeetingsInput) {
  const limit = input.limit ?? DEFAULT_MEETINGS;
  const only = input.meeting_ids ? new Set(input.meeting_ids) : null;
  const meetings: ReviewedMeeting[] = [];
  let listed = 0;
  let more = false;
  for (let offset = 0; offset < MAX_LISTED; offset += PAGE_SIZE) {
    const page = await listMeetings({
      query: input.query ?? null,
      series_id: null,
      folder_path: input.folder_path ?? null,
      limit: PAGE_SIZE,
      offset,
    });
    for (const item of page.meetings) {
      listed += 1;
      if (only && !only.has(item.id)) continue;
      if (!inRange(meetingDate(item), input)) continue;
      if (meetings.length === limit) {
        more = true;
        break;
      }
      const meeting = await getMeeting({ meeting_id: item.id });
      if (input.person && !tookPart(meeting, input.person)) continue;
      meetings.push(reviewMeeting(meeting));
    }
    if (more || page.meetings.length < PAGE_SIZE) break;
    // Meetings come newest first: past the start of the range, no later
    // page can hold one in it.
    const oldest = page.meetings[page.meetings.length - 1];
    if (input.from && oldest && meetingDate(oldest) < input.from) break;
  }
  return {
    meetings,
    listed,
    more,
    message: more
      ? "More meetings match. Narrow the dates or raise limit to read them."
      : undefined,
  };
}

export const buildReviewMeetingsTool = () =>
  tool({
    description:
      "Read many meetings at once for a report across them: each meeting's summary, participants, action items (with assignee, status and due date) and highlights, newest first. Use it for commitments by person, decisions, open questions, or how a project went over a period, filtered by dates, folder, title or participant. To follow one topic, find its meetings with semantic_search or search_meetings first. Cite each point's meeting.",
    inputSchema: reviewMeetingsInputSchema,
    execute: reviewMeetings,
  });
