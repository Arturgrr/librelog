import { type Node as PMNode } from "prosemirror-model";
import { type EditorState, Plugin, PluginKey } from "prosemirror-state";
import { Decoration, DecorationSet } from "prosemirror-view";

import { getChangedTextblockRanges, type ChangedRange } from "./changed-ranges";

// `/` nests a tag under another, like `#project/checkout`.
const HASHTAG_REGEX =
  /#([\p{L}\p{N}_\p{Emoji}\p{Emoji_Component}]+(?:[-/][\p{L}\p{N}_\p{Emoji}\p{Emoji_Component}]+)*)/gu;
const LEADING_PUNCTUATION_REGEX = /^[([{<"'`]+/u;
const HTTP_PREFIXES = ["http://", "https://", "www."];

const normalizeUrlToken = (token: string): string => {
  const normalized = token.replace(LEADING_PUNCTUATION_REGEX, "");

  if (normalized.toLowerCase().startsWith("www.")) {
    return `https://${normalized}`;
  }

  return normalized;
};

const isUrlFragmentHashtag = (text: string, hashtagStart: number): boolean => {
  const beforeHashtag = text.slice(0, hashtagStart);
  const tokenStart = beforeHashtag.search(/\S+$/u);

  if (tokenStart < 0) {
    return false;
  }

  const token = beforeHashtag.slice(tokenStart);
  const normalizedToken = token
    .replace(LEADING_PUNCTUATION_REGEX, "")
    .toLowerCase();

  if (!HTTP_PREFIXES.some((prefix) => normalizedToken.startsWith(prefix))) {
    return false;
  }

  try {
    const parsed = new URL(normalizeUrlToken(token));
    return Boolean(parsed.hostname && parsed.hostname.includes("."));
  } catch {
    return false;
  }
};

export const findHashtags = (
  text: string,
): Array<{ tag: string; start: number; end: number }> => {
  const matches: Array<{ tag: string; start: number; end: number }> = [];
  let match;

  HASHTAG_REGEX.lastIndex = 0;

  while ((match = HASHTAG_REGEX.exec(text)) !== null) {
    const start = match.index;

    if (isUrlFragmentHashtag(text, start)) {
      continue;
    }

    const tag = match[1].trim();

    if (!tag) {
      continue;
    }

    matches.push({
      tag,
      start,
      end: start + match[0].length,
    });
  }

  return matches;
};

function hashtagsAwayFromCaret(state: EditorState): Set<string> {
  const tags = new Set<string>();
  const { empty, head } = state.selection;
  state.doc.descendants((node, pos) => {
    if (!node.isText || !node.text) return;
    if (node.marks.some((mark) => mark.type.name === "code")) return;
    for (const { tag, start, end } of findHashtags(node.text)) {
      const beingTyped = empty && head > pos + start && head <= pos + end;
      if (!beingTyped) tags.add(tag);
    }
  });
  return tags;
}

/**
 * Reports each hashtag once the person is done writing it: when the caret
 * leaves it, not at every letter. Those already there on opening don't count.
 */
export function hashtagCommitPlugin(onCommit: (tag: string) => void) {
  return new Plugin({
    key: new PluginKey("hashtagCommit"),
    view(view) {
      let known = hashtagsAwayFromCaret(view.state);
      let typing = false;
      return {
        update(view, previous) {
          const changed = !previous.doc.eq(view.state.doc);
          if (!changed && !typing) return;
          const found = hashtagsAwayFromCaret(view.state);
          typing = changed;
          // Content that arrives while the person isn't writing here was
          // loaded, not typed.
          if (view.hasFocus()) {
            for (const tag of found) if (!known.has(tag)) onCommit(tag);
          }
          known = found;
        },
      };
    },
  });
}

export const hashtagPluginKey = new PluginKey("hashtagDecoration");

export function hashtagPlugin({
  onOpen,
}: { onOpen?: (tag: string) => void } = {}) {
  return new Plugin({
    key: hashtagPluginKey,
    state: {
      init(_config, state) {
        return buildHashtagDecorationSet(state.doc);
      },
      apply(tr, decorationSet) {
        let next = decorationSet.map(tr.mapping, tr.doc);
        if (!tr.docChanged) {
          return next;
        }

        const changedTextblockRanges = getChangedTextblockRanges(tr.doc, [tr]);
        for (const range of changedTextblockRanges) {
          next = next.remove(next.find(range.from, range.to));
        }

        return next.add(
          tr.doc,
          buildHashtagDecorations(tr.doc, changedTextblockRanges),
        );
      },
    },
    props: {
      decorations(state) {
        return hashtagPluginKey.getState(state);
      },
      handleClick(view, _pos, event) {
        if (!onOpen || !(event.metaKey || event.ctrlKey)) return false;
        const target = event.target;
        const element =
          target instanceof Element ? target.closest(".hashtag") : null;
        if (!element || !view.dom.contains(element)) return false;
        onOpen(element.textContent?.replace(/^#/, "") ?? "");
        return true;
      },
    },
  });
}

function buildHashtagDecorationSet(doc: PMNode) {
  return DecorationSet.create(doc, buildHashtagDecorations(doc));
}

function buildHashtagDecorations(doc: PMNode, ranges?: ChangedRange[]) {
  const decorations: Decoration[] = [];
  const visitRange = (from: number, to: number) => {
    doc.nodesBetween(from, to, (node: PMNode, pos: number) => {
      if (!node.isText || !node.text) return;
      for (const match of findHashtags(node.text)) {
        decorations.push(
          Decoration.inline(pos + match.start, pos + match.end, {
            class: "hashtag",
          }),
        );
      }
    });
  };

  if (ranges) {
    for (const range of ranges) {
      visitRange(range.from, range.to);
    }
  } else {
    visitRange(0, doc.content.size);
  }

  return decorations;
}
