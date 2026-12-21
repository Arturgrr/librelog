import type { NodeSpec } from "prosemirror-model";

// Rich blocks shared by the note schema and the markdown mirror schema. They
// live outside the React views so the markdown schema can import them without
// pulling React in.

export const CALLOUT_KINDS = [
  "note",
  "info",
  "tip",
  "success",
  "warning",
  "danger",
] as const;

export type CalloutKind = (typeof CALLOUT_KINDS)[number];

export function normalizeCalloutKind(value: unknown): CalloutKind {
  const kind = typeof value === "string" ? value.toLowerCase() : "";
  return (CALLOUT_KINDS as readonly string[]).includes(kind)
    ? (kind as CalloutKind)
    : "note";
}

export const calloutNodeSpec: NodeSpec = {
  content: "block+",
  group: "block",
  defining: true,
  attrs: {
    // Unknown kinds (Obsidian has many) are kept verbatim and styled as notes.
    kind: { default: "note" },
    // Kept as plain text so Obsidian/GitHub style `> [!tip] Title` survives a
    // round trip without inventing an editable title node.
    title: { default: "" },
  },
  parseDOM: [
    {
      tag: 'div[data-type="callout"]',
      contentElement: "[data-callout-body]",
      getAttrs(dom) {
        const el = dom as HTMLElement;
        return {
          kind: el.getAttribute("data-kind") || "note",
          title: el.getAttribute("data-title") ?? "",
        };
      },
    },
  ],
  toDOM(node) {
    return [
      "div",
      {
        "data-type": "callout",
        "data-kind": node.attrs.kind,
        "data-title": node.attrs.title || null,
      },
      ["div", { "data-callout-body": "" }, 0],
    ];
  },
};

export const toggleNodeSpec: NodeSpec = {
  content: "toggleSummary block+",
  group: "block",
  defining: true,
  attrs: { open: { default: true } },
  parseDOM: [
    {
      tag: "details",
      getAttrs(dom) {
        return { open: (dom as HTMLElement).hasAttribute("open") };
      },
    },
    {
      tag: 'div[data-type="toggle"]',
      getAttrs(dom) {
        return {
          open: (dom as HTMLElement).getAttribute("data-open") !== "false",
        };
      },
    },
  ],
  toDOM(node) {
    return [
      "div",
      {
        "data-type": "toggle",
        "data-open": node.attrs.open ? "true" : "false",
      },
      0,
    ];
  },
};

export const toggleSummaryNodeSpec: NodeSpec = {
  content: "inline*",
  defining: true,
  parseDOM: [{ tag: "summary" }, { tag: 'div[data-type="toggle-summary"]' }],
  toDOM() {
    return ["div", { "data-type": "toggle-summary" }, 0];
  },
};

export const tableOfContentsNodeSpec: NodeSpec = {
  group: "block",
  atom: true,
  selectable: true,
  parseDOM: [{ tag: 'nav[data-type="table-of-contents"]' }],
  toDOM() {
    return ["nav", { "data-type": "table-of-contents" }];
  },
};

// A display formula kept as LaTeX source. There is no math renderer in the
// editor bundle, so it shows as a monospaced block; `$$` fences keep it
// readable by every markdown tool that understands math.
export const mathBlockNodeSpec: NodeSpec = {
  content: "text*",
  marks: "",
  group: "block",
  code: true,
  defining: true,
  parseDOM: [
    { tag: 'div[data-type="math-block"]', preserveWhitespace: "full" },
  ],
  toDOM() {
    return ["div", { "data-type": "math-block" }, 0];
  },
};
