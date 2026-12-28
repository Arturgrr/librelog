// CSV files for the Dictionary, in the columns Microsoft Teams' custom
// dictionary uses (only the first two are read), and for replacements.
// Adapted from Hex at 96d8ed31 (`src/dictation/vocabulary/csv.rs`); see
// THIRD_PARTY_NOTICES.md.

import type { Replacement, VocabularyEntry } from "@anlg/plugin-dictation";

import { parseDragonWords } from "./dragon";

import {
  MAX_DICTIONARY_TERM_LENGTH,
  MAX_DICTIONARY_TERMS,
  MAX_SOUNDS_LIKE,
  parseSoundsLikeText,
} from "~/stt/keywords";

/** The most a file may hold to be imported. */
export const MAX_IMPORT_BYTES = 4 * 1024 * 1024;

export const DICTIONARY_HEADER =
  "Term (required),Sounds like,Long form of the term (for acronyms),Definition and context";
export const REPLACEMENTS_HEADER = "When I say,Write";

// The bounds dictation applies replacements within (dictation-core `replace.rs`).
export const MAX_REPLACEMENTS = 100;
export const MAX_FROM_LENGTH = 100;
export const MAX_TO_LENGTH = 2_000;

export type ImportError = "tooLarge" | "notText" | "unclosedQuote";

export type ImportSummary = {
  /** New entries, appended in file order. */
  added: string[];
  /** Existing entries the file changed, each once. */
  updated: string[];
  /** What the limits refused: each refused entry once, and each dropped spelling. */
  skipped: number;
};

export class CsvImportError extends Error {
  constructor(readonly reason: ImportError) {
    super(reason);
  }
}

// Text in an 8-bit encoding has no NUL bytes, so a file with them is UTF-16;
// ASCII characters put the NUL second in little-endian. TextDecoder drops the
// byte order mark of the encoding it is told.
function utf16(bytes: Uint8Array) {
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return "utf-16le";
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return "utf-16be";
  const nuls = [0, 0];
  for (let index = 0; index < Math.min(bytes.length, 4096); index += 1)
    if (bytes[index] === 0) nuls[index % 2] += 1;
  if (nuls[0] === 0 && nuls[1] === 0) return null;
  return nuls[1] >= nuls[0] ? "utf-16le" : "utf-16be";
}

/**
 * Text of a picked file, without its BOM, within the size limit: UTF-8, the
 * UTF-16 Dragon and Excel export, or Windows-1252, as old word lists use.
 */
export async function readImportFile(
  file: Blob,
  maxBytes = MAX_IMPORT_BYTES,
): Promise<string> {
  if (file.size > maxBytes) throw new CsvImportError("tooLarge");
  const bytes = new Uint8Array(await file.arrayBuffer());
  const wide = utf16(bytes);
  let text: string;
  try {
    text = new TextDecoder(wide ?? "utf-8", { fatal: true }).decode(bytes);
  } catch {
    if (wide) throw new CsvImportError("notText");
    text = new TextDecoder("windows-1252").decode(bytes);
  }
  // Only a file that isn't text, or was misread, holds control characters.
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u0008\u000E-\u001F\u007F-\u009F]/.test(text))
    throw new CsvImportError("notText");
  return text.replace(/^\uFEFF/, "");
}

/**
 * RFC 4180 records: quoted fields keep commas and line breaks, and a doubled
 * quote inside one is a quote. Lenient otherwise: a quote opens a field only
 * where it starts, and text after a closing quote is kept. The one refusal is
 * a quoted field the text ends inside.
 *
 * With `bareQuotesDoubled`, as VoiceInk writes them, quotes are doubled also in
 * a field that isn't quoted: one that starts with an even number of them.
 */
export function parseCsv(
  text: string,
  { bareQuotesDoubled = false } = {},
): string[][] {
  const records: string[][] = [];
  let record: string[] = [];
  let field = "";
  let quoted = false;
  const characters = [...text.replace(/^\uFEFF/, "")];
  for (let index = 0; index < characters.length; index += 1) {
    const character = characters[index];
    if (quoted) {
      if (character === '"' && characters[index + 1] === '"') {
        field += '"';
        index += 1;
      } else if (character === '"') {
        quoted = false;
      } else {
        field += character;
      }
      continue;
    }
    if (
      bareQuotesDoubled &&
      character === '"' &&
      characters[index + 1] === '"' &&
      (field !== "" || startsBare(characters, index))
    ) {
      field += '"';
      index += 1;
    } else if (character === '"' && field === "") {
      quoted = true;
    } else if (character === ",") {
      record.push(field);
      field = "";
    } else if (character === "\r" || character === "\n") {
      if (character === "\r" && characters[index + 1] === "\n") index += 1;
      record.push(field);
      records.push(record);
      record = [];
      field = "";
    } else {
      field += character;
    }
  }
  if (quoted) throw new CsvImportError("unclosedQuote");
  if (field !== "" || record.length > 0) {
    record.push(field);
    records.push(record);
  }
  return records;
}

/** Whether the quotes at `index`, where a field starts, are all of its text and none around it. */
function startsBare(characters: string[], index: number) {
  let end = index;
  while (characters[end] === '"') end += 1;
  const next = characters[end];
  // Nothing but two quotes is an empty field.
  return (end - index) % 2 === 0 && next !== undefined && !/[,\r\n]/.test(next);
}

/** The rows that name something, after a header naming the first column one of `headers`. */
function rows(text: string, headers: string[]): string[][] {
  const result: string[][] = [];
  let first = true;
  for (const fields of parseCsv(text)) {
    if (fields.every((field) => !field.trim())) continue;
    const name = (fields[0] ?? "").trim();
    if (first) {
      first = false;
      if (headers.includes(name.toLocaleLowerCase())) continue;
    }
    if (name) result.push(fields);
  }
  return result;
}

/** The terms of a Dragon word list, or of a CSV file. */
export function parseDictionaryFile(text: string): VocabularyEntry[] {
  return parseDragonWords(text) ?? parseDictionaryCsv(text);
}

export function parseDictionaryCsv(text: string): VocabularyEntry[] {
  return rows(text, ["term", "term (required)"]).map((fields) => ({
    term: fields[0].trim(),
    soundsLike: parseSoundsLikeText(fields[1] ?? ""),
  }));
}

// "phrase = text", "phrase -> text", "phrase → text" or a tab between them.
const LIST_SEPARATOR = /\t|\s*(?:->|=>|→)\s*|\s+=\s+/;

/**
 * Replacements from a CSV file or a plain list, one per line, with the phrase
 * and its text split by the first separator in {@link LIST_SEPARATOR}; a list
 * line keeps any commas in its text. A file with the CSV header, as exported,
 * is read as CSV only, so a phrase holding a separator comes back whole.
 */
export function parseReplacementsCsv(text: string): Replacement[] {
  const headed = /^\uFEFF?\s*"?(when i say|from)"?\s*,/i.test(text);
  return rows(text, ["when i say", "from"]).map((fields) => {
    const listed = headed ? null : LIST_SEPARATOR.exec(fields[0]);
    if (listed) {
      const line = fields.join(",");
      return {
        from: line.slice(0, listed.index).trim(),
        to: line.slice(listed.index + listed[0].length).trim(),
      };
    }
    return { from: fields[0].trim(), to: (fields[1] ?? "").trim() };
  });
}

const clean = (text: string) => text.trim().replace(/\s+/g, " ");
const key = (text: string) => clean(text).toLocaleLowerCase();
const length = (text: string) => [...text].length;

/**
 * `entries` with the imported ones merged in: a term already listed keeps its
 * entry and gains the spellings it lacks, and a new term is appended. Terms
 * that are too short or too long, new terms past the list's limit, and
 * spellings that are too long or past a term's limit are skipped.
 */
export function mergeDictionary(
  entries: (VocabularyEntry & { disabled?: boolean })[],
  imported: VocabularyEntry[],
): {
  entries: (VocabularyEntry & { disabled?: boolean })[];
  summary: ImportSummary;
} {
  // An entry turned off stays off.
  const next = entries.map((entry) => ({
    ...entry,
    soundsLike: [...(entry.soundsLike ?? [])],
  }));
  const summary: ImportSummary = { added: [], updated: [], skipped: 0 };
  const refused = new Set<string>();
  const skipTerm = (term: string) => {
    if (refused.has(key(term))) return;
    refused.add(key(term));
    summary.skipped += 1;
  };
  for (const row of imported) {
    const term = clean(row.term);
    if (!term) continue;
    if (length(term) < 2 || length(term) > MAX_DICTIONARY_TERM_LENGTH) {
      skipTerm(term);
      continue;
    }
    let entry = next.find((candidate) => key(candidate.term) === key(term));
    const isNew = !entry;
    if (!entry) {
      if (next.length >= MAX_DICTIONARY_TERMS) {
        skipTerm(term);
        continue;
      }
      entry = { term, soundsLike: [] };
      next.push(entry);
      summary.added.push(term);
    }
    let gained = false;
    for (const spelling of (row.soundsLike ?? []).map(clean)) {
      if (length(spelling) > MAX_DICTIONARY_TERM_LENGTH) {
        summary.skipped += 1;
        continue;
      }
      if (
        !spelling ||
        key(spelling) === key(entry.term) ||
        entry.soundsLike.some((kept) => key(kept) === key(spelling))
      ) {
        continue;
      }
      if (entry.soundsLike.length >= MAX_SOUNDS_LIKE) {
        summary.skipped += 1;
        continue;
      }
      entry.soundsLike.push(spelling);
      gained = true;
    }
    if (
      gained &&
      !isNew &&
      !summary.added.some((added) => key(added) === key(term)) &&
      !summary.updated.some((updated) => key(updated) === key(term))
    ) {
      summary.updated.push(entry.term);
    }
  }
  return { entries: next, summary };
}

/**
 * `replacements` with the imported ones merged in: a phrase already listed
 * takes the file's text, and a new one is appended. Rows without text to
 * write, phrases or text past their lengths, and new phrases past the list's
 * limit are skipped.
 */
export function mergeReplacements(
  replacements: Replacement[],
  imported: Replacement[],
): { replacements: Replacement[]; summary: ImportSummary } {
  const next = replacements.map((entry) => ({ ...entry }));
  const summary: ImportSummary = { added: [], updated: [], skipped: 0 };
  for (const row of imported) {
    const from = row.from.trim();
    const to = row.to.trim();
    if (
      !from ||
      !to ||
      length(from) > MAX_FROM_LENGTH ||
      length(to) > MAX_TO_LENGTH
    ) {
      summary.skipped += 1;
      continue;
    }
    const existing = next.find((entry) => key(entry.from) === key(from));
    if (existing) {
      if (existing.to === to) continue;
      existing.to = to;
      if (!summary.updated.some((updated) => key(updated) === key(from))) {
        summary.updated.push(existing.from);
      }
      continue;
    }
    if (next.length >= MAX_REPLACEMENTS) {
      summary.skipped += 1;
      continue;
    }
    next.push({ from, to });
    summary.added.push(from);
  }
  return { replacements: next, summary };
}

/**
 * The Dictionary with what another app was taught added after what it holds.
 * Unlike a file the person edits and brings back, the other app never changes
 * an entry that is already here, turned off or not, and of its own duplicates
 * the first counts.
 */
export function mergeOutsideVocabulary(
  entries: (VocabularyEntry & { disabled?: boolean })[],
  replacements: Replacement[],
  found: {
    terms: string[];
    replacements: { shortcut: string; phrase: string }[];
  },
) {
  const once = <T>(items: T[], name: (item: T) => string) => {
    const seen = new Set<string>();
    return items.filter((item) => {
      const known = seen.has(key(name(item)));
      seen.add(key(name(item)));
      return !known;
    });
  };
  const terms = once(found.terms, (term) => term);
  const phrases = once(found.replacements, ({ shortcut }) => shortcut);
  const known = new Set(replacements.map(({ from }) => key(from)));
  const fresh = phrases.filter(({ shortcut }) => !known.has(key(shortcut)));

  const words = mergeDictionary(
    entries,
    terms.map((term) => ({ term, soundsLike: [] })),
  );
  const phrased = mergeReplacements(
    replacements,
    fresh.map(({ shortcut, phrase }) => ({ from: shortcut, to: phrase })),
  );
  const skipped = words.summary.skipped + phrased.summary.skipped;
  return {
    entries: words.entries,
    replacements: phrased.replacements,
    newTerms: words.summary.added,
    newReplacements: phrased.replacements.slice(replacements.length),
    alreadyHere:
      terms.length +
      phrases.length -
      words.summary.added.length -
      phrased.summary.added.length -
      skipped,
    skipped,
  };
}

function field(value: string) {
  return /[",\r\n]/.test(value) ? `"${value.replace(/"/g, '""')}"` : value;
}

/** The Dictionary as a file: the header, then each term, its spellings joined by ", ", and two empty cells. */
export function renderDictionaryCsv(entries: VocabularyEntry[]): string {
  return [
    DICTIONARY_HEADER,
    ...entries.map(
      (entry) =>
        `${field(entry.term)},${field((entry.soundsLike ?? []).join(", "))},,`,
    ),
    "",
  ].join("\n");
}

export function renderReplacementsCsv(replacements: Replacement[]): string {
  return [
    REPLACEMENTS_HEADER,
    ...replacements.map((entry) => `${field(entry.from)},${field(entry.to)}`),
    "",
  ].join("\n");
}
