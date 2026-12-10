import { generateText, type LanguageModel, Output } from "ai";
import { z } from "zod";

import {
  stripSummaryMarkers,
  type SummarySource,
} from "~/session/citations/markers";

const MAX_OUTPUT_TOKENS = 4_096;
const GENERATION_TIMEOUT_MS = 90_000;
const ISO_DATE = /^\d{4}-\d{2}-\d{2}$/;
const SELF_ALIASES = new Set(["me", "i", "you", "myself", "eu", "você"]);

const extractionSchema = z.object({
  items: z.array(
    z.object({
      text: z.string(),
      owner: z.string().nullable(),
      due: z.string().nullable(),
      sources: z.array(z.string()),
    }),
  ),
  addressed: z.array(z.string()),
});

export type RawExtraction = z.infer<typeof extractionSchema>;

export type OwnerCandidate = { humanId: string; name: string; self: boolean };

export type ExtractedActionItem = {
  text: string;
  ownerName: string;
  ownerHumanId: string;
  dueAt: string;
  sourceMs: number | null;
};

export type PreviousOpenItem = { id: string; text: string };

const SYSTEM_PROMPT = `You list the action items of a meeting from its summary.

- An action item is a task someone agreed to do after the meeting. Leave out decisions, topics and things already done.
- Write each item as one short imperative sentence in the summary's language, without the owner's name.
- owner: the person responsible, written exactly as in the participant list, "me" for the note's owner, or null when nobody is named.
- due: the due date as YYYY-MM-DD only when the summary states one; resolve relative dates against the meeting date. Otherwise null.
- sources: the source ids such as "s4" that end the item's line in the summary, or [].
- addressed: the ids of previous open items this meeting completed or settled. Leave the others out.
- Return an empty list when there are no action items.`;

export async function extractActionItems({
  model,
  summary,
  meetingDate,
  owners,
  previousOpenItems,
  sources,
  signal,
}: {
  model: LanguageModel;
  summary: string;
  meetingDate: string;
  owners: OwnerCandidate[];
  previousOpenItems: PreviousOpenItem[];
  sources: Map<string, SummarySource>;
  signal?: AbortSignal;
}): Promise<{ items: ExtractedActionItem[]; addressed: string[] }> {
  const prompt = JSON.stringify({
    meeting_date: meetingDate,
    participants: owners.map((owner) =>
      owner.self ? `${owner.name || "me"} (me)` : owner.name,
    ),
    previous_open_items: previousOpenItems,
    summary,
  });
  const result = await generateText({
    model,
    system: SYSTEM_PROMPT,
    prompt,
    output: Output.object({ schema: extractionSchema }),
    maxRetries: 1,
    maxOutputTokens: MAX_OUTPUT_TOKENS,
    timeout: { totalMs: GENERATION_TIMEOUT_MS },
    abortSignal: signal,
  });
  return parseExtraction(
    result.output as RawExtraction,
    owners,
    sources,
    new Set(previousOpenItems.map((item) => item.id)),
  );
}

/** Cleans the model's answer: drops empty and repeated items, invalid dates and unknown ids. */
export function parseExtraction(
  raw: RawExtraction,
  owners: OwnerCandidate[],
  sources: Map<string, SummarySource>,
  previousIds: Set<string>,
): { items: ExtractedActionItem[]; addressed: string[] } {
  const seen = new Set<string>();
  const items: ExtractedActionItem[] = [];
  for (const item of raw.items ?? []) {
    const text = stripSummaryMarkers(item.text ?? "")
      .replace(/\s+/g, " ")
      .trim();
    const key = actionItemKey(text);
    if (!key || seen.has(key)) continue;
    seen.add(key);
    const owner = resolveOwner(item.owner ?? "", owners);
    items.push({
      text,
      ownerName: owner.name,
      ownerHumanId: owner.humanId,
      dueAt: normalizeDueDate(item.due),
      sourceMs: firstSourceMs(item.sources ?? [], sources),
    });
  }
  return {
    items,
    addressed: [...new Set(raw.addressed ?? [])].filter((id) =>
      previousIds.has(id),
    ),
  };
}

export function resolveOwner(
  name: string,
  owners: OwnerCandidate[],
): { name: string; humanId: string } {
  const cleaned = name
    .replace(/\(me\)$/i, "")
    .replace(/\s+/g, " ")
    .trim();
  if (!cleaned) return { name: "", humanId: "" };
  const lower = cleaned.toLowerCase();
  const self = owners.find((owner) => owner.self);
  if (self && (SELF_ALIASES.has(lower) || /\(me\)$/i.test(name.trim()))) {
    return { name: self.name, humanId: self.humanId };
  }
  const exact = owners.filter(
    (owner) => owner.name && owner.name.toLowerCase() === lower,
  );
  if (exact.length === 1) {
    return { name: exact[0]!.name, humanId: exact[0]!.humanId };
  }
  const byFirstName = owners.filter(
    (owner) => owner.name && owner.name.toLowerCase().split(" ")[0] === lower,
  );
  if (byFirstName.length === 1) {
    return { name: byFirstName[0]!.name, humanId: byFirstName[0]!.humanId };
  }
  return { name: cleaned, humanId: "" };
}

export function actionItemKey(text: string): string {
  return text
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();
}

function normalizeDueDate(value: string | null | undefined): string {
  const date = value?.trim() ?? "";
  if (!ISO_DATE.test(date)) return "";
  const parsed = new Date(`${date}T00:00:00Z`);
  return !Number.isNaN(parsed.getTime()) &&
    parsed.toISOString().startsWith(date)
    ? date
    : "";
}

function firstSourceMs(
  ids: string[],
  sources: Map<string, SummarySource>,
): number | null {
  for (const id of ids) {
    const source = sources.get(id.replace(/^\[|\]$/g, "").trim());
    if (source?.source === "transcript" && source.startMs !== null) {
      return source.startMs;
    }
  }
  return null;
}
