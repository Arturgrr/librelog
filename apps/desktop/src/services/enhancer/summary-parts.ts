import type { Segment, Transcript } from "@anlg/plugin-template";

import { ensureBuiltinServer } from "~/ai/builtin-fetch";
import type { ModelParameters } from "~/ai/model-parameters";

// Local servers often run with a 4K context unless set otherwise (Ollama and
// LM Studio by default, Apple's on-device model always).
const LOCAL_CONTEXT_TOKENS = 4_096;
const LOCAL_PROVIDERS = new Set([
  "apple_foundation",
  "builtin",
  "lmstudio",
  "ollama",
  "unsloth",
]);
const CUSTOM_CONTEXT_TOKENS = 8_192;
const HOSTED_CONTEXT_TOKENS = 128_000;
const MIN_OUTPUT_RESERVE_TOKENS = 512;
const MAX_OUTPUT_RESERVE_TOKENS = 4_096;
// Below this a part holds too little of the meeting to be worth a call.
export const MIN_PART_TOKENS = 512;

const WIDE_CHARACTER_RE = /[ᄀ-ᇿ぀-ヿ㄰-㆏㐀-䶿一-鿿가-힯豈-﫿]/gu;

/**
 * A deliberately high token estimate: about 3.5 characters per token, and
 * one per character for Chinese, Japanese and Korean.
 */
export function estimateTokens(text: string): number {
  const wide = text.match(WIDE_CHARACTER_RE)?.length ?? 0;
  return Math.ceil((text.length - wide) / 3.5 + wide);
}

export async function resolveContextWindow(
  llm: { provider: string; model: string } | null | undefined,
  parameters: ModelParameters | undefined,
  deps: { builtinContext: (model: string) => Promise<number> } = {
    builtinContext: async (model) => (await ensureBuiltinServer(model)).context,
  },
): Promise<number> {
  if (parameters?.contextWindow) return parameters.contextWindow;
  if (!llm) return CUSTOM_CONTEXT_TOKENS;
  if (llm.provider === "builtin") {
    return deps.builtinContext(llm.model).catch(() => LOCAL_CONTEXT_TOKENS);
  }
  if (LOCAL_PROVIDERS.has(llm.provider)) return LOCAL_CONTEXT_TOKENS;
  if (llm.provider === "custom") return CUSTOM_CONTEXT_TOKENS;
  return HOSTED_CONTEXT_TOKENS;
}

/** Room kept for the answer when deciding how much of the meeting fits. */
export function outputReserveTokens(
  contextWindow: number,
  maxTokens: number | undefined,
): number {
  if (maxTokens) return Math.min(maxTokens, Math.floor(contextWindow / 2));
  return Math.min(
    MAX_OUTPUT_RESERVE_TOKENS,
    Math.max(MIN_OUTPUT_RESERVE_TOKENS, Math.floor(contextWindow / 4)),
  );
}

function segmentTokens(segment: Segment): number {
  return estimateTokens(
    `${segment.id ? `[${segment.id}] ` : ""}${segment.speaker}: ${segment.text}\n`,
  );
}

export function transcriptTokens(transcripts: Transcript[]): number {
  return transcripts.reduce(
    (total, transcript) =>
      total +
      transcript.segments.reduce((sum, seg) => sum + segmentTokens(seg), 0),
    0,
  );
}

/**
 * Consecutive parts of similar size whose lines each fit in `budget` tokens.
 * A line too long for one part is split at spaces and keeps its source id.
 */
export function splitTranscripts(
  transcripts: Transcript[],
  budget: number,
): Transcript[][] {
  const limit = Math.max(MIN_PART_TOKENS, budget);
  const total = transcriptTokens(transcripts);
  const target = Math.min(limit, Math.ceil(total / Math.ceil(total / limit)));
  const parts: Transcript[][] = [];
  let current: Transcript[] = [];
  let currentTokens = 0;

  const close = () => {
    if (currentTokens === 0) return;
    parts.push(current);
    current = [];
    currentTokens = 0;
  };
  const add = (transcript: Transcript, segment: Segment, tokens: number) => {
    let last = current[current.length - 1];
    if (!last || last.startedAt !== transcript.startedAt) {
      last = { ...transcript, segments: [] };
      current.push(last);
    }
    last.segments.push(segment);
    currentTokens += tokens;
  };

  for (const transcript of transcripts) {
    for (const segment of transcript.segments) {
      for (const piece of splitLongSegment(segment, limit)) {
        const tokens = segmentTokens(piece);
        if (currentTokens > 0 && currentTokens + tokens > target) close();
        add(transcript, piece, tokens);
      }
    }
  }
  close();
  return parts;
}

function splitLongSegment(segment: Segment, limit: number): Segment[] {
  if (segmentTokens(segment) <= limit) return [segment];
  const pieces: Segment[] = [];
  let text = "";
  for (const word of segment.text.split(/(\s+)/u)) {
    if (
      text &&
      segmentTokens({ ...segment, text: text + word }) > limit &&
      word.trim()
    ) {
      pieces.push({ ...segment, text: text.trim() });
      text = "";
    }
    text += word;
  }
  if (text.trim()) pieces.push({ ...segment, text: text.trim() });
  return pieces;
}

/** Consecutive groups of texts that each fit in `budget` tokens. */
export function groupByBudget(texts: string[], budget: number): string[][] {
  const groups: string[][] = [];
  let current: string[] = [];
  let currentTokens = 0;
  for (const text of texts) {
    const tokens = estimateTokens(text);
    if (current.length > 0 && currentTokens + tokens > budget) {
      groups.push(current);
      current = [];
      currentTokens = 0;
    }
    current.push(text);
    currentTokens += tokens;
  }
  if (current.length > 0) groups.push(current);
  return groups;
}
