// Dragon's "Export custom word and phrase list": a TXT file, or the Windows
// XML one, whose entries read "written\\spoken". Adapted from OpenWhispr at
// 72ed1b6f (`src/helpers/dragonImport.js`); see THIRD_PARTY_NOTICES.md. Unlike
// it, the spoken form is kept, as a misheard spelling of its term.

import type { VocabularyEntry } from "@anlg/plugin-dictation";

const HEADER = /^\uFEFF?\s*@version\s*=\s*plato(-utf8)?\s*$/im;
// Any markup: Dragon's own is `<WordExport>` after a declaration.
const WORD_EXPORT = /^\uFEFF?\s*<[?!A-Za-z][\s\S]*?<WordExport\b/;
const NAME = /\sname="([^"]*)"/;
const ENTITIES: Record<string, string> = {
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
};

function decodeEntities(value: string) {
  return value.replace(
    /&(#x[0-9a-f]+|#\d+|amp|lt|gt|quot|apos);/gi,
    (whole, reference: string) => {
      if (!reference.startsWith("#")) return ENTITIES[reference.toLowerCase()];
      const code = /^#x/i.test(reference)
        ? parseInt(reference.slice(2), 16)
        : parseInt(reference.slice(1), 10);
      return code <= 0x10ffff ? String.fromCodePoint(code) : whole;
    },
  );
}

// The last separator wins, because a written form can itself hold a
// backslash. "\\" is the separator since Dragon 11, and "\" the one before.
function entry(value: string): VocabularyEntry | null {
  const double = value.lastIndexOf("\\\\");
  const at = double === -1 ? value.lastIndexOf("\\") : double;
  if (at === -1) return { term: value, soundsLike: [] };
  const term = value.slice(0, at).trim();
  const spoken = value.slice(at + (double === -1 ? 1 : 2)).trim();
  return term ? { term, soundsLike: spoken ? [spoken] : [] } : null;
}

// Where a tag closes, skipping any ">" inside its quoted values.
function tagEnd(text: string, from: number) {
  let quoted = false;
  for (let index = from; index < text.length; index += 1) {
    if (text[index] === '"') quoted = !quoted;
    else if (text[index] === ">" && !quoted) return index;
  }
  return -1;
}

// One forward scan rather than an XML parser: the file is a list of
// `<Word name="…">`, and its DOCTYPE names an address nothing should fetch.
function xmlNames(text: string) {
  const names: string[] = [];
  let from = 0;
  for (;;) {
    const start = text.indexOf("<Word", from);
    if (start === -1) return names;
    from = start + "<Word".length;
    if (/\w/.test(text[from] ?? "")) continue;
    const end = tagEnd(text, from);
    if (end === -1) return names;
    const name = NAME.exec(text.slice(start, end));
    if (name) names.push(decodeEntities(name[1]));
    from = end + 1;
  }
}

/**
 * The entries of a Dragon word list, or null when `text` isn't one: its XML,
 * its `@Version` first line, or a line with Dragon's double separator.
 */
export function parseDragonWords(text: string): VocabularyEntry[] | null {
  const xml = WORD_EXPORT.test(text);
  if (!xml && !HEADER.test(text.split(/\r\n|\r|\n/, 1)[0])) {
    if (!/^[^",\r\n]*\S\\\\\S/m.test(text)) return null;
  }
  const values = xml
    ? xmlNames(text)
    : text
        .replace(/^\uFEFF/, "")
        .split(/\r\n|\r|\n/)
        .filter((line) => !HEADER.test(line));
  return values
    .map((value) => value.trim())
    .filter(Boolean)
    .map(entry)
    .filter((entry) => entry !== null);
}
