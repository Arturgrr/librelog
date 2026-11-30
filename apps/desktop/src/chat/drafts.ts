// Mail apps and Windows refuse longer mailto links: Outlook and the shell stop
// near 2,048 characters.
export const MAX_MAILTO_LENGTH = 2_000;
const TRUNCATION_MARK = "\n\n[…]";

export type EmailDraft = {
  to?: string[];
  cc?: string[];
  subject: string;
  body: string;
};

export type EventDraft = {
  title: string;
  start: Date;
  end: Date;
  description?: string;
  location?: string;
  attendees?: string[];
};

const encode = (value: string) =>
  encodeURIComponent(value.replace(/\r?\n/g, "\r\n"));

const encodeAddresses = (addresses: string[] | undefined) =>
  (addresses ?? [])
    .map((address) => address.trim())
    .filter(Boolean)
    .map((address) => encodeURIComponent(address).replace(/%40/g, "@"))
    .join(",");

function mailtoWithBody(draft: EmailDraft, body: string) {
  const query = [
    draft.cc?.length ? `cc=${encodeAddresses(draft.cc)}` : null,
    draft.subject ? `subject=${encode(draft.subject)}` : null,
    body ? `body=${encode(body)}` : null,
  ].filter(Boolean);
  return `mailto:${encodeAddresses(draft.to)}${query.length ? `?${query.join("&")}` : ""}`;
}

/**
 * A mailto link for the draft. A body too long for one is cut to fit, and
 * `truncated` says so, so the full text can go on the clipboard instead.
 */
export function buildMailtoUrl(
  draft: EmailDraft,
  maxLength = MAX_MAILTO_LENGTH,
): { url: string; truncated: boolean } {
  const full = mailtoWithBody(draft, draft.body);
  if (full.length <= maxLength) return { url: full, truncated: false };

  let low = 0;
  let high = draft.body.length;
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    const url = mailtoWithBody(
      draft,
      `${draft.body.slice(0, mid)}${TRUNCATION_MARK}`,
    );
    if (url.length <= maxLength) low = mid;
    else high = mid - 1;
  }
  // Never end on half of a surrogate pair.
  const cut = /[\uD800-\uDBFF]$/.test(draft.body.slice(0, low)) ? low - 1 : low;
  return {
    url: mailtoWithBody(
      draft,
      `${draft.body.slice(0, cut).trimEnd()}${TRUNCATION_MARK}`,
    ),
    truncated: true,
  };
}

const icsDate = (date: Date) =>
  date
    .toISOString()
    .replace(/[-:]/g, "")
    .replace(/\.\d{3}/, "");

const icsText = (value: string) =>
  value
    .replace(/\\/g, "\\\\")
    .replace(/;/g, "\\;")
    .replace(/,/g, "\\,")
    .replace(/\r?\n/g, "\\n");

// RFC 5545 lines are at most 75 octets; longer ones continue after a space.
function foldLine(line: string): string {
  const encoder = new TextEncoder();
  const parts: string[] = [];
  let current = "";
  let size = 0;
  for (const char of line) {
    const charSize = encoder.encode(char).length;
    const limit = parts.length === 0 ? 75 : 74;
    if (size + charSize > limit) {
      parts.push(current);
      current = "";
      size = 0;
    }
    current += char;
    size += charSize;
  }
  parts.push(current);
  return parts.join("\r\n ");
}

/** An iCalendar file with one event, which calendar apps import. */
export function buildIcs(
  event: EventDraft,
  {
    now = new Date(),
    uid = crypto.randomUUID(),
  }: { now?: Date; uid?: string } = {},
): string {
  const attendees = (event.attendees ?? [])
    .map((address) => address.trim())
    .filter(Boolean)
    .map((address) => `ATTENDEE;RSVP=TRUE:mailto:${address}`);
  return [
    "BEGIN:VCALENDAR",
    "VERSION:2.0",
    "PRODID:-//Librelog//Follow-up//EN",
    "CALSCALE:GREGORIAN",
    "METHOD:PUBLISH",
    "BEGIN:VEVENT",
    `UID:${uid}@librelog`,
    `DTSTAMP:${icsDate(now)}`,
    `DTSTART:${icsDate(event.start)}`,
    `DTEND:${icsDate(event.end)}`,
    `SUMMARY:${icsText(event.title)}`,
    event.description ? `DESCRIPTION:${icsText(event.description)}` : null,
    event.location ? `LOCATION:${icsText(event.location)}` : null,
    ...attendees,
    "END:VEVENT",
    "END:VCALENDAR",
  ]
    .filter((line): line is string => line !== null)
    .map(foldLine)
    .join("\r\n")
    .concat("\r\n");
}

/** The event a draft_calendar_event call describes, or why it can't be one. */
export function parseEventDraft(input: {
  title: string;
  start: string;
  durationMinutes?: number;
  description?: string;
  location?: string;
  attendees?: string[];
}): { event: EventDraft } | { error: string } {
  const start = new Date(input.start);
  if (Number.isNaN(start.getTime())) {
    return {
      error: `"${input.start}" is not a date and time. Use ISO 8601, such as 2026-12-03T15:00.`,
    };
  }
  const minutes = input.durationMinutes ?? 30;
  if (!Number.isFinite(minutes) || minutes <= 0 || minutes > 24 * 60) {
    return { error: "durationMinutes must be between 1 and 1440." };
  }
  return {
    event: {
      title: input.title.trim() || "Follow-up",
      start,
      end: new Date(start.getTime() + minutes * 60_000),
      description: input.description,
      location: input.location,
      attendees: input.attendees,
    },
  };
}
