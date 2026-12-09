import type { JSONContent } from "@anlg/editor/markdown";
import type { Transcript } from "@anlg/plugin-template";

export type ChatCitation = {
  label: number;
  sessionId: string;
  ms: number | null;
};

export type SummarySource =
  | { source: "transcript"; startMs: number | null; excerpt: string }
  | { source: "note" };

export const NOTE_SOURCE_ID = "note";

const CHAT_MARKER =
  /\[m:([A-Za-z0-9][A-Za-z0-9_-]*)(?:@(?:(\d{1,2}):)?(\d{1,3}):([0-5]\d))?\]/g;
const SUMMARY_MARKER =
  /[ \t]*\[((?:s\d+|note)(?:[ \t]*,[ \t]*(?:s\d+|note))*)\]/g;
const CODE = /(```[\s\S]*?(?:```|$)|~~~[\s\S]*?(?:~~~|$)|`[^`\n]*`)/g;
const EXCERPT_MAX_CHARS = 280;

export function formatCitationTime(ms: number): string {
  const totalSeconds = Math.max(0, Math.floor(ms / 1000));
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
}

function mapOutsideCode(text: string, map: (prose: string) => string) {
  return text
    .split(CODE)
    .map((part, index) => (index % 2 === 1 ? part : map(part)))
    .join("");
}

function citationMs(
  hours: string | undefined,
  minutes: string | undefined,
  seconds: string | undefined,
): number | null {
  if (minutes === undefined || seconds === undefined) return null;
  return (
    ((Number(hours ?? 0) * 60 + Number(minutes)) * 60 + Number(seconds)) * 1000
  );
}

/**
 * Replaces `[m:<session id>@<mm:ss>]` markers outside code with numbered
 * `#cite-N` links. Anything that is not a complete marker stays as text.
 */
export function linkChatCitations(text: string): {
  markdown: string;
  citations: ChatCitation[];
} {
  const citations: ChatCitation[] = [];
  const labels = new Map<string, number>();
  const markdown = mapOutsideCode(text, (prose) =>
    prose.replace(
      CHAT_MARKER,
      (_match, sessionId: string, hours, minutes, seconds) => {
        const ms = citationMs(hours, minutes, seconds);
        const key = `${sessionId}@${ms ?? ""}`;
        let label = labels.get(key);
        if (label === undefined) {
          label = citations.length + 1;
          labels.set(key, label);
          citations.push({ label, sessionId, ms });
        }
        return `[${label}](#cite-${label})`;
      },
    ),
  );
  return { markdown, citations };
}

export function citationLabelFromHref(href: unknown): number | null {
  if (typeof href !== "string") return null;
  const match = /#cite-(\d+)$/.exec(href);
  return match ? Number(match[1]) : null;
}

export function stripChatCitations(text: string): string {
  return mapOutsideCode(text, (prose) =>
    prose.replace(new RegExp(`[ \\t]*${CHAT_MARKER.source}`, "g"), ""),
  );
}

export function stripSummaryMarkers(text: string): string {
  return mapOutsideCode(text, (prose) => prose.replace(SUMMARY_MARKER, ""));
}

export function collectSummarySources(
  transcripts: Transcript[],
  hasNote: boolean,
): Map<string, SummarySource> {
  const sources = new Map<string, SummarySource>();
  for (const segment of transcripts.flatMap((t) => t.segments)) {
    if (!segment.id) continue;
    const excerpt = `${segment.speaker}: ${segment.text}`.trim();
    sources.set(segment.id, {
      source: "transcript",
      startMs: segment.startMs,
      excerpt:
        excerpt.length > EXCERPT_MAX_CHARS
          ? `${excerpt.slice(0, EXCERPT_MAX_CHARS - 1).trimEnd()}…`
          : excerpt,
    });
  }
  if (hasNote) sources.set(NOTE_SOURCE_ID, { source: "note" });
  return sources;
}

function sourceRefNode(source: SummarySource): JSONContent {
  return {
    type: "sourceRef",
    attrs:
      source.source === "note"
        ? { source: "note", startMs: null, excerpt: null }
        : {
            source: "transcript",
            startMs: source.startMs,
            excerpt: source.excerpt,
          },
  };
}

function splitSourceMarkers(
  node: JSONContent,
  sources: Map<string, SummarySource>,
): JSONContent[] {
  const text = node.text ?? "";
  if (node.marks?.some((mark) => mark.type === "code")) return [node];

  const out: JSONContent[] = [];
  let last = 0;
  const pushText = (value: string) => {
    if (value) out.push({ ...node, text: value });
  };
  for (const match of text.matchAll(SUMMARY_MARKER)) {
    pushText(text.slice(last, match.index));
    last = match.index + match[0].length;
    const ids = new Set(match[1]!.split(",").map((id) => id.trim()));
    for (const id of ids) {
      const source = sources.get(id);
      if (source) out.push(sourceRefNode(source));
    }
  }
  if (last === 0) return [node];
  pushText(text.slice(last));
  return out;
}

/**
 * Turns the model's trailing `[s4]`/`[note]` markers into `sourceRef` nodes.
 * Markers naming an id the prompt did not contain are dropped.
 */
export function attachSummarySources(
  doc: JSONContent,
  sources: Map<string, SummarySource>,
): JSONContent {
  if (doc.type === "codeBlock" || !doc.content) return doc;
  return {
    ...doc,
    content: doc.content.flatMap((child) =>
      child.type === "text"
        ? splitSourceMarkers(child, sources)
        : [attachSummarySources(child, sources)],
    ),
  };
}
