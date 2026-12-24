import type { Node as PMNode } from "prosemirror-model";
import { Plugin, PluginKey } from "prosemirror-state";
import { Decoration, DecorationSet, type EditorView } from "prosemirror-view";

import type { JSONContent } from "../note";

type Range = { from: number; to: number };
type Line = { text: string; positions: number[] };

const changeHighlightsPluginKey = new PluginKey<DecorationSet>(
  "changeHighlights",
);

/** Marks the text a change brought in, until setChangeHighlights clears it. */
export function changeHighlightsPlugin(): Plugin<DecorationSet> {
  return new Plugin<DecorationSet>({
    key: changeHighlightsPluginKey,
    state: {
      init: () => DecorationSet.empty,
      apply(tr, decorations) {
        const ranges = tr.getMeta(changeHighlightsPluginKey) as
          | Range[]
          | undefined;
        if (ranges) {
          return DecorationSet.create(
            tr.doc,
            ranges.map(({ from, to }) =>
              Decoration.inline(from, to, { class: "note-change-highlight" }),
            ),
          );
        }
        return tr.docChanged
          ? decorations.map(tr.mapping, tr.doc)
          : decorations;
      },
    },
    props: {
      decorations: (state) => changeHighlightsPluginKey.getState(state),
    },
  });
}

/**
 * Highlights what `after` says that `before` did not, wherever the document
 * still says it. Text written since is not part of the change.
 */
export function setChangeHighlights(
  view: EditorView,
  change: { before: JSONContent; after: JSONContent } | null,
) {
  const current = changeHighlightsPluginKey.getState(view.state);
  if (!current || (!change && current === DecorationSet.empty)) return;
  let ranges: Range[] = [];
  if (change) {
    try {
      const { schema } = view.state;
      ranges = changedRanges(
        view.state.doc,
        schema.nodeFromJSON(change.before),
        schema.nodeFromJSON(change.after),
      );
    } catch {
      // A document this editor cannot read has nothing to highlight.
    }
  }
  view.dispatch(
    view.state.tr
      .setMeta(changeHighlightsPluginKey, ranges)
      .setMeta("addToHistory", false),
  );
}

export function changedRanges(
  doc: PMNode,
  before: PMNode,
  after: PMNode,
): Range[] {
  const beforeLines = textLines(before).map((line) => line.text);
  const afterLines = textLines(after).map((line) => line.text);
  const changed = new Map<string, Array<{ start: number; end: number }>>();
  for (const { left, right } of gaps(beforeLines, afterLines)) {
    right.forEach((text, index) => {
      if (!text.trim() || beforeLines.includes(text)) return;
      const previous = left.length === right.length ? left[index] : undefined;
      changed.set(
        text,
        previous
          ? changedWords(previous, text)
          : [{ start: 0, end: text.length }],
      );
    });
  }

  return textLines(doc).flatMap((line) =>
    (changed.get(line.text) ?? []).map(({ start, end }) => ({
      from: line.positions[start],
      to: line.positions[end - 1] + 1,
    })),
  );
}

/** Each text block's characters, with where they are in the document. */
function textLines(doc: PMNode): Line[] {
  const lines: Line[] = [];
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    let text = "";
    const positions: number[] = [];
    node.forEach((child, offset) => {
      if (!child.isText) return;
      for (let index = 0; index < child.text!.length; index++) {
        positions.push(pos + 1 + offset + index);
      }
      text += child.text;
    });
    lines.push({ text, positions });
    return false;
  });
  return lines;
}

function changedWords(before: string, after: string) {
  const words = (text: string) => text.match(/\s+|[\p{L}\p{N}]+|./gu) ?? [];
  const ranges: Array<{ start: number; end: number }> = [];
  let offset = 0;
  let common = 0;
  for (const { kept, right } of gaps(words(before), words(after))) {
    offset += kept.join("").length;
    common += kept.join("").trim().length;
    const length = right.join("").length;
    const last = ranges[ranges.length - 1];
    if (right.join("").trim()) {
      // Two changes with only a space between them read as one.
      if (last && offset - last.end <= 1) last.end = offset + length;
      else ranges.push({ start: offset, end: offset + length });
    }
    offset += length;
  }
  // Two sentences that share little are not an edit of one another.
  return common * 3 < after.trim().length
    ? [{ start: 0, end: after.length }]
    : ranges;
}

/**
 * Splits two lists where they agree: each step has the items both kept, then
 * the items that differ after them.
 */
function gaps(left: string[], right: string[]) {
  const lengths = Array.from(
    { length: left.length + 1 },
    () => new Uint32Array(right.length + 1),
  );
  for (let i = left.length - 1; i >= 0; i--) {
    for (let j = right.length - 1; j >= 0; j--) {
      lengths[i][j] =
        left[i] === right[j]
          ? lengths[i + 1][j + 1] + 1
          : Math.max(lengths[i + 1][j], lengths[i][j + 1]);
    }
  }
  const steps = [{ kept: [], left: [], right: [] }] as Array<{
    kept: string[];
    left: string[];
    right: string[];
  }>;
  let i = 0;
  let j = 0;
  while (i < left.length || j < right.length) {
    let step = steps[steps.length - 1];
    if (i < left.length && j < right.length && left[i] === right[j]) {
      if (step.left.length || step.right.length) {
        step = { kept: [], left: [], right: [] };
        steps.push(step);
      }
      step.kept.push(left[i]);
      i++;
      j++;
    } else if (
      j >= right.length ||
      (i < left.length && lengths[i + 1][j] >= lengths[i][j + 1])
    ) {
      step.left.push(left[i++]);
    } else {
      step.right.push(right[j++]);
    }
  }
  return steps;
}
