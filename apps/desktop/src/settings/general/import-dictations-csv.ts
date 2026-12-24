import type { OutsideDictation } from "~/dictation/history/store";
import { parseCsv } from "~/settings/dictionary/csv";

/**
 * The dictations of a CSV file such as the one VoiceInk's history exports:
 * https://tryvoiceink.com/docs/transcription-history says what it holds (the
 * original text, the enhanced text and the date among others) but not how its
 * columns are named, so they are found by those words. `null` when the file
 * has no such columns. A row without text or a date is left out.
 */
export async function parseDictationsCsv(
  text: string,
): Promise<OutsideDictation[] | null> {
  const [header = [], ...rows] = parseCsv(text);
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
  for (const row of rows) {
    const heard = (row[raw] ?? "").trim();
    const written = (enhanced < 0 ? "" : (row[enhanced] ?? "")).trim() || heard;
    const createdAt = Date.parse((row[date] ?? "").trim());
    if (!written || Number.isNaN(createdAt)) continue;
    found.push({
      id: `csv-${await digest(`${createdAt}\n${heard || written}`)}`,
      createdAt,
      rawText: heard || written,
      finalText: written,
      appName: null,
      language: null,
    });
  }
  return found;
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
