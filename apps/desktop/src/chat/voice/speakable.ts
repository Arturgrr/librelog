import { stripChatCitations } from "~/session/citations/markers";

/** Where a sentence or a line ends, so what comes before can be read. */
const BOUNDARY = /[.!?…]["'”’)\]*_]*\s+|\n+/g;

/** An answer's Markdown as it should sound. */
export function speakable(markdown: string): string {
  return stripChatCitations(markdown)
    .replace(/(```|~~~)[\s\S]*?(\1|$)/g, " ")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, " ")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/<https?:\/\/[^>]*>|https?:\/\/\S+/g, " ")
    .replace(/^[ \t]*\|?[ \t:|-]*-{3,}[ \t:|-]*$/gm, " ")
    .replace(/^[ \t]*\|(.*)\|[ \t]*$/gm, (_, row: string) =>
      row.split("|").join(", "),
    )
    .replace(/^[ \t]*(#{1,6}|>|[-*+]|\d+[.)])[ \t]+(\[[ xX]\][ \t]+)?/gm, "")
    .replace(/[*_~`]{1,3}(?=\S)|(?<=\S)[*_~`]{1,3}/g, "")
    .replace(/[ \t]+/g, " ")
    .trim();
}

/**
 * The sentences of `text` after `from` that can be read already, and where
 * they end. A code block is left until it closes; `done` takes the rest.
 */
export function takeSentences(
  text: string,
  from: number,
  done: boolean,
): { sentences: string[]; end: number } {
  const rest = text.slice(from);
  let end = done ? rest.length : 0;
  if (!done) {
    for (const match of rest.matchAll(BOUNDARY))
      end = match.index + match[0].length;
    const fences = [...rest.slice(0, end).matchAll(/```|~~~/g)];
    if (fences.length % 2 === 1) end = fences[fences.length - 1].index;
  }
  const spoken = speakable(rest.slice(0, end));
  const sentences: string[] = [];
  let start = 0;
  for (const match of spoken.matchAll(BOUNDARY)) {
    sentences.push(spoken.slice(start, match.index + match[0].length));
    start = match.index + match[0].length;
  }
  sentences.push(spoken.slice(start));
  return {
    sentences: sentences
      .map((sentence) => sentence.trim())
      .filter((sentence) => /[\p{L}\p{N}]/u.test(sentence)),
    end: from + end,
  };
}
