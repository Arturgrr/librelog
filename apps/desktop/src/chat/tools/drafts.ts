import { tool } from "ai";
import { z } from "zod";

import { parseEventDraft } from "~/chat/drafts";

// The draft is shown in the chat for the user to open in their own app, so
// running the tool only checks it.
export const buildDraftEmailTool = () =>
  tool({
    description:
      "Show an email draft, such as a meeting follow-up, that the user can open in their mail app or copy. Write the complete body in plain text. Use the participants' email addresses when they are known; never invent addresses.",
    inputSchema: z.object({
      to: z.array(z.string()).optional().describe("Recipient email addresses"),
      cc: z.array(z.string()).optional().describe("Copied email addresses"),
      subject: z.string().describe("The subject line"),
      body: z.string().describe("The complete email body in plain text"),
    }),
    execute: async (params: { subject: string; body: string }) =>
      params.subject.trim() || params.body.trim()
        ? { status: "ok" }
        : { status: "error", message: "The email needs a subject or a body." },
  });

export const buildDraftCalendarEventTool = () =>
  tool({
    description:
      "Show a calendar event draft, such as a follow-up meeting, that the user can add to their calendar app. Resolve relative dates against the current date.",
    inputSchema: z.object({
      title: z.string().describe("The event title"),
      start: z
        .string()
        .describe(
          "Start as ISO 8601, such as 2026-12-03T15:00. Without an offset it is the user's local time.",
        ),
      durationMinutes: z
        .number()
        .optional()
        .describe("Length in minutes; 30 when omitted"),
      description: z
        .string()
        .optional()
        .describe("Agenda or notes for the event"),
      location: z.string().optional(),
      attendees: z
        .array(z.string())
        .optional()
        .describe("Attendee email addresses"),
    }),
    execute: async (params: {
      title: string;
      start: string;
      durationMinutes?: number;
    }) => {
      const parsed = parseEventDraft(params);
      return "error" in parsed
        ? { status: "error", message: parsed.error }
        : { status: "ok" };
    },
  });
