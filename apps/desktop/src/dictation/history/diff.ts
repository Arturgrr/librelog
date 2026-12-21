export type DiffPart = { kind: "same" | "added" | "removed"; text: string };

/** Past this many words on a side, the two texts show as one replaced by the other. */
const MAX_WORDS = 2_000;

/**
 * What changed from `before` to `after`, word by word (whitespace stays with
 * the word before it), as the longest run of words both keep with the rest
 * removed or added. Adjacent parts of one kind are joined.
 */
export function diffWords(before: string, after: string): DiffPart[] {
  const a = tokens(before);
  const b = tokens(after);
  if (a.length > MAX_WORDS || b.length > MAX_WORDS) {
    return join([
      { kind: "removed", text: before },
      { kind: "added", text: after },
    ]);
  }

  // lengths[i][j]: the longest common run of a[i..] and b[j..].
  const lengths = Array.from({ length: a.length + 1 }, () =>
    new Array<number>(b.length + 1).fill(0),
  );
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      lengths[i][j] =
        key(a[i]) === key(b[j])
          ? lengths[i + 1][j + 1] + 1
          : Math.max(lengths[i + 1][j], lengths[i][j + 1]);
    }
  }

  const parts: DiffPart[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (key(a[i]) === key(b[j])) {
      // The later text's spacing, since that is what is shown.
      parts.push({ kind: "same", text: b[j] });
      i++;
      j++;
    } else if (lengths[i + 1][j] >= lengths[i][j + 1]) {
      parts.push({ kind: "removed", text: a[i++] });
    } else {
      parts.push({ kind: "added", text: b[j++] });
    }
  }
  while (i < a.length) parts.push({ kind: "removed", text: a[i++] });
  while (j < b.length) parts.push({ kind: "added", text: b[j++] });
  return join(parts);
}

/** Whether `parts` change anything. */
export function hasChanges(parts: DiffPart[]) {
  return parts.some((part) => part.kind !== "same");
}

function tokens(text: string) {
  return text.match(/\S+\s*|^\s+/gu) ?? [];
}

function key(token: string) {
  return token.trimEnd();
}

function join(parts: DiffPart[]) {
  const joined: DiffPart[] = [];
  for (const part of parts) {
    if (!part.text) continue;
    const last = joined[joined.length - 1];
    if (last?.kind === part.kind) last.text += part.text;
    else joined.push({ ...part });
  }
  return joined;
}
