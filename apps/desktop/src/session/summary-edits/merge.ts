import { json2md } from "@anlg/editor/markdown";
import type { JSONContent } from "@anlg/editor/note";

const LIST_TYPES = new Set(["bulletList", "orderedList", "taskList"]);
const DOCUMENT: JSONContent = { type: "doc" };

// `points` are the keys of a list's items; empty for any other block.
type Block = { node: JSONContent; key: string; points: Set<string> };

/**
 * The replacement a model wrote, with every block it left as it was taken
 * from the summary itself: Markdown has no room for a point's sources.
 */
export function keepUnchangedBlocks(
  before: JSONContent,
  after: JSONContent,
): JSONContent {
  return { ...after, content: keepUnchanged(DOCUMENT, before, after) };
}

function keepUnchanged(
  parent: JSONContent,
  before: JSONContent,
  after: JSONContent,
): JSONContent[] {
  const left = blocks(parent, before.content);
  const right = blocks(parent, after.content);
  const pairs = matchBlocks(left, right);
  const result: JSONContent[] = [];
  let i = 0;
  let j = 0;
  for (const [nextI, nextJ] of [...pairs, [left.length, right.length]]) {
    const oldGap = left.slice(i, nextI);
    const newGap = right.slice(j, nextJ);
    if (sameList(oldGap, newGap)) {
      const [oldList] = oldGap;
      const [newList] = newGap;
      result.push({
        ...newList.node,
        content: keepUnchanged(newList.node, oldList.node, newList.node),
      });
    } else {
      result.push(...newGap.map((block) => block.node));
    }
    if (nextI < left.length && nextJ < right.length) {
      const [old, next] = [left[nextI], right[nextJ]];
      result.push(
        old.key === next.key
          ? old.node
          : {
              ...next.node,
              content: keepUnchanged(next.node, old.node, next.node),
            },
      );
    }
    i = nextI + 1;
    j = nextJ + 1;
  }
  return result;
}

/**
 * Takes a change back out of a summary that may have been edited since:
 * `current` with everything that went from `before` to `after` reversed,
 * except where someone wrote over it. `keptEdits` says there was such a place.
 */
export function undoChange({
  before,
  after,
  current,
}: {
  before: JSONContent;
  after: JSONContent;
  current: JSONContent;
}): { document: JSONContent; keptEdits: boolean; changed: boolean } {
  const { nodes, keptEdits } = undoBlocks(DOCUMENT, before, after, current);
  const document = {
    ...current,
    content: nodes.length > 0 ? nodes : [{ type: "paragraph" }],
  };
  return {
    document,
    keptEdits,
    changed: json2md(document).trim() !== json2md(current).trim(),
  };
}

function undoBlocks(
  parent: JSONContent,
  before: JSONContent,
  after: JSONContent,
  current: JSONContent,
): { nodes: JSONContent[]; keptEdits: boolean } {
  const base = blocks(parent, after.content);
  const old = blocks(parent, before.content);
  const now = blocks(parent, current.content);
  const inOld = new Map(matchBlocks(base, old));
  const inNow = new Map(matchBlocks(base, now));

  const nodes: JSONContent[] = [];
  let keptEdits = false;
  const undoList = (baseList: Block, oldList: Block, nowList: Block) => {
    const list = undoBlocks(
      nowList.node,
      oldList.node,
      baseList.node,
      nowList.node,
    );
    keptEdits ||= list.keptEdits;
    if (list.nodes.length > 0) {
      nodes.push({ ...nowList.node, content: list.nodes });
    }
  };
  let from = { base: 0, old: 0, now: 0 };
  const stable = base
    .map((_, index) => index)
    .filter((index) => inOld.has(index) && inNow.has(index))
    .map((index) => ({
      base: index,
      old: inOld.get(index)!,
      now: inNow.get(index)!,
    }));
  for (const to of [
    ...stable,
    { base: base.length, old: old.length, now: now.length },
  ]) {
    const baseGap = base.slice(from.base, to.base);
    const oldGap = old.slice(from.old, to.old);
    const nowGap = now.slice(from.now, to.now);
    if (sameBlocks(nowGap, baseGap)) {
      nodes.push(...oldGap.map((block) => block.node));
    } else if (sameBlocks(baseGap, oldGap) || sameBlocks(nowGap, oldGap)) {
      nodes.push(...nowGap.map((block) => block.node));
    } else if (baseGap.length === 0) {
      // The change took text out here and someone wrote new text: keep both.
      nodes.push(...[...oldGap, ...nowGap].map((block) => block.node));
    } else if (sameList(baseGap, oldGap) && sameList(baseGap, nowGap)) {
      undoList(baseGap[0], oldGap[0], nowGap[0]);
    } else if (contains(nowGap, baseGap)) {
      // Someone only wrote around the change.
      let next = 0;
      for (const block of nowGap) {
        if (block.key !== baseGap[next]?.key) nodes.push(block.node);
        else if (next++ === 0) nodes.push(...oldGap.map(({ node }) => node));
      }
    } else {
      nodes.push(...nowGap.map((block) => block.node));
      keptEdits = true;
    }
    if (to.now < now.length && to.base < base.length) {
      const [baseBlock, oldBlock, nowBlock] = [
        base[to.base],
        old[to.old],
        now[to.now],
      ];
      if (baseBlock.key === oldBlock.key) nodes.push(nowBlock.node);
      else if (baseBlock.key === nowBlock.key) nodes.push(oldBlock.node);
      else undoList(baseBlock, oldBlock, nowBlock);
    }
    from = { base: to.base + 1, old: to.old + 1, now: to.now + 1 };
  }
  return { nodes, keptEdits };
}

function blocks(
  parent: JSONContent,
  content: JSONContent[] | undefined,
): Block[] {
  return (content ?? [])
    .map((node) => {
      const wrapped =
        parent.type === "doc" ? node : { ...parent, content: [node] };
      return {
        node,
        key: json2md({ type: "doc", content: [wrapped] }).trim(),
        points: new Set(
          LIST_TYPES.has(node.type ?? "")
            ? blocks(node, node.content).map((item) => item.key)
            : [],
        ),
      };
    })
    .filter(
      ({ node, key }) => key || node.type !== "paragraph" || node.content,
    );
}

function sameBlocks(left: Block[], right: Block[]): boolean {
  return (
    left.length === right.length &&
    left.every((block, index) => block.key === right[index].key)
  );
}

/** Whether `all` has every one of `some`, in order, maybe with more between. */
function contains(all: Block[], some: Block[]): boolean {
  let next = 0;
  for (const block of all) {
    if (block.key === some[next]?.key) next++;
  }
  return next === some.length;
}

function sameList(left: Block[], right: Block[]): boolean {
  return (
    left.length === 1 &&
    right.length === 1 &&
    left[0].node.type === right[0].node.type &&
    LIST_TYPES.has(left[0].node.type ?? "")
  );
}

/** The same block, or the same list with some of its points changed. */
function matches(left: Block, right: Block): boolean {
  if (left.key === right.key) return true;
  if (left.node.type !== right.node.type) return false;
  return [...left.points].some((point) => right.points.has(point));
}

/** Index pairs of the longest run of blocks both sides have, in order. */
function matchBlocks(left: Block[], right: Block[]): Array<[number, number]> {
  const lengths = Array.from(
    { length: left.length + 1 },
    () => new Uint32Array(right.length + 1),
  );
  for (let i = left.length - 1; i >= 0; i--) {
    for (let j = right.length - 1; j >= 0; j--) {
      lengths[i][j] = matches(left[i], right[j])
        ? lengths[i + 1][j + 1] + 1
        : Math.max(lengths[i + 1][j], lengths[i][j + 1]);
    }
  }
  const pairs: Array<[number, number]> = [];
  let i = 0;
  let j = 0;
  while (i < left.length && j < right.length) {
    if (matches(left[i], right[j])) {
      pairs.push([i++, j++]);
    } else if (lengths[i + 1][j] >= lengths[i][j + 1]) {
      i++;
    } else {
      j++;
    }
  }
  return pairs;
}
