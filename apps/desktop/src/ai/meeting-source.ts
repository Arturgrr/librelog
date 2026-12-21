import type { SessionContentSnapshot } from "~/session/content-queries";

const SPACE = /\s+/g;

function clean(text: string) {
  return text.replace(SPACE, " ").trim();
}

/** `text` cut to at most `max` characters, at a word when one is near. */
export function truncateAtWord(text: string, max: number): string {
  if (text.length <= max) return text;
  const slice = text.slice(0, max + 1);
  const lastSpace = slice.lastIndexOf(" ");
  const end = lastSpace > max * 0.6 ? lastSpace : max;
  return `${slice.slice(0, end).trim()}…`;
}

/**
 * One meeting as a model reads it: title, date and people, then its summaries
 * and notes, and the transcript too when `transcript` is set or there is
 * nothing else to read. At most `max` characters.
 */
export function meetingSourceText(
  snapshot: SessionContentSnapshot,
  { max, transcript = false }: { max: number; transcript?: boolean },
): string {
  const people = snapshot.participants
    .map((person) =>
      [
        person.name,
        person.jobTitle && `(${person.jobTitle})`,
        person.organization && `at ${person.organization}`,
      ]
        .filter(Boolean)
        .join(" "),
    )
    .filter(Boolean);
  const summaries = snapshot.enhancedNotes
    .slice()
    .sort((left, right) => left.position - right.position)
    .map((note) => clean(note.markdown || note.content))
    .filter(Boolean);
  const notes = clean(snapshot.rawMarkdown || snapshot.rawContent);
  const words = clean(
    snapshot.transcripts
      .flatMap((item) => item.words)
      .map((word) => word.text)
      .join(" "),
  );
  const text = [
    `Meeting: ${snapshot.title.trim() || "Untitled"}`,
    `Date: ${snapshot.createdAt.slice(0, 10)}`,
    people.length > 0 ? `Participants: ${people.join(", ")}` : "",
    summaries.length > 0 ? `Summary: ${summaries.join("\n")}` : "",
    notes ? `Notes: ${notes}` : "",
    words && (transcript || (summaries.length === 0 && !notes))
      ? `Transcript: ${words}`
      : "",
  ]
    .filter(Boolean)
    .join("\n");
  return truncateAtWord(text, max);
}
