import { createSession } from "~/session/queries/creation";

const MAX_TITLE_LENGTH = 60;

/**
 * A voice memo as a note: its first words as the title, cut at a word, and
 * each line of the dictation a paragraph, written as said, without Markdown.
 */
export function voiceMemoNote(text: string) {
  const lines = text
    .split(/\n+/u)
    .map((line) => line.trim())
    .filter(Boolean);
  const first = lines[0] ?? "";
  const cut = first.lastIndexOf(" ", MAX_TITLE_LENGTH);
  const title =
    first.length <= MAX_TITLE_LENGTH
      ? first
      : `${first.slice(0, cut > 0 ? cut : MAX_TITLE_LENGTH).replace(/[\s,;:.]+$/u, "")}…`;
  return {
    title,
    doc: {
      type: "doc",
      content: lines.map((line) => ({
        type: "paragraph",
        content: [{ type: "text", text: line }],
      })),
    },
  };
}

/** Saves a voice memo's text as a new note; resolves its id. */
export function saveVoiceMemo(text: string) {
  const { title, doc } = voiceMemoNote(text);
  return createSession(title, undefined, { raw_md: JSON.stringify(doc) });
}
