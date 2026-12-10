import type { NodeSpec } from "prosemirror-model";

// A summary point's source: a transcript excerpt or the user's own note.
// It is metadata, so markdown, plain-text copy and exports leave it out.
export const sourceRefNodeSpec: NodeSpec = {
  group: "inline",
  inline: true,
  atom: true,
  selectable: false,
  attrs: {
    source: { default: "transcript" },
    startMs: { default: null },
    excerpt: { default: null },
  },
  leafText: () => "",
  parseDOM: [
    {
      tag: 'span[data-type="source-ref"]',
      getAttrs(dom) {
        const el = dom as HTMLElement;
        const startMs = Number(el.getAttribute("data-start-ms"));
        return {
          source:
            el.getAttribute("data-source") === "note" ? "note" : "transcript",
          startMs:
            el.hasAttribute("data-start-ms") && Number.isFinite(startMs)
              ? startMs
              : null,
          excerpt: el.getAttribute("data-excerpt"),
        };
      },
    },
  ],
  toDOM(node) {
    const attrs: Record<string, string> = {
      "data-type": "source-ref",
      "data-source": String(node.attrs.source),
    };
    if (typeof node.attrs.startMs === "number") {
      attrs["data-start-ms"] = String(node.attrs.startMs);
    }
    if (node.attrs.excerpt) attrs["data-excerpt"] = String(node.attrs.excerpt);
    return ["span", attrs];
  },
};
