import type { OutsideDictation } from "~/dictation/history/store";
import { parseCsv } from "~/settings/dictionary/csv";

/**
 * The dictations of a CSV file such as the one VoiceInk's history exports:
 * https://tryvoiceink.com/docs/transcription-history says what it holds (the
 * original text, the enhanced text and the date among others) but not how its
 * columns are named, so they are found by those words. `null` when the file
 * has no such columns. A row without text or a date is left out.
 *
 * VoiceInk's own file is told by its first columns, which its
 * `VoiceInkCSVExportService.swift` writes.
 */
export async function parseDictationsCsv(
  text: string,
): Promise<OutsideDictation[] | null> {
  const voiceInk = /^\uFEFF?original transcript,enhanced transcript,/i.test(
    text,
  );
  const [header = [], ...rows] = parseCsv(text, {
    bareQuotesDoubled: voiceInk,
  });
  // As read before 0.26: only the text in the fields differs.
  const formerRows = voiceInk ? parseCsv(text).slice(1) : rows;
  const names = header.map((name) => name.trim().toLowerCase());
  const column = (...words: RegExp[]) => {
    for (const word of words) {
      const index = names.findIndex((name) => word.test(name));
      if (index >= 0) return index;
    }
    return -1;
  };
  const raw = column(/\boriginal\b/, /^(text|transcript|transcription)$/);
  const date = column(/^(timestamp|date)$/, /\b(timestamp|date|created)\b/);
  const enhanced = column(
    /\benhanced\b.*\b(text|transcript|transcription)\b/,
    /^enhanced$/,
  );
  if (raw < 0 || date < 0) return null;

  const found: OutsideDictation[] = [];
  for (const [index, row] of rows.entries()) {
    const heard = (row[raw] ?? "").trim();
    const improved = (enhanced < 0 ? "" : (row[enhanced] ?? "")).trim();
    const written = (enhancementFailed(improved) ? "" : improved) || heard;
    const createdAt = Date.parse((row[date] ?? "").trim());
    if (!written || Number.isNaN(createdAt)) continue;
    const id = await idOf(createdAt, heard || written);
    const former = (formerRows[index]?.[raw] ?? "").trim();
    found.push({
      id,
      formerId:
        former && former !== heard ? await idOf(createdAt, former) : null,
      createdAt,
      rawText: heard || written,
      finalText: written,
      appName: null,
      language: null,
    });
  }
  return found;
}

// How the enhanced text begins when it is only why the enhancement failed, in
// each language VoiceInk has. `crates/meeting-import/src/local.rs` has the
// same list.
const ENHANCEMENT_FAILED = [
  "enhancement failed:",
  "verbesserung fehlgeschlagen:",
  "échec de l'amélioration\u00a0:",
  "ai補正に失敗しました：",
  "润色失败：",
];

function enhancementFailed(text: string) {
  const lower = text.toLowerCase();
  return ENHANCEMENT_FAILED.some((start) => lower.startsWith(start));
}

async function idOf(createdAt: number, heard: string) {
  return `csv-${await digest(`${createdAt}\n${heard}`)}`;
}

async function digest(text: string) {
  const bytes = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(text),
  );
  return [...new Uint8Array(bytes).slice(0, 16)]
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}
