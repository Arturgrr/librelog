import {
  type NodeViewComponentProps,
  useEditorEventCallback,
  useEditorState,
} from "@handlewithcare/react-prosemirror";
import type { Node as PMNode } from "prosemirror-model";
import { forwardRef, type ReactNode } from "react";

import {
  CaretRight,
  CheckCircle,
  Info,
  Lightbulb,
  Note,
  Warning,
  WarningCircle,
} from "@anlg/ui/components/icons";
import { cn } from "@anlg/utils";

import { useEditorLabels } from "../labels";
import { CALLOUT_KINDS, normalizeCalloutKind } from "./block-specs";
import { getSafeNodePos } from "./error-boundary";

type BlockViewProps = NodeViewComponentProps & { children?: ReactNode };

const CALLOUT_ICONS = {
  note: Note,
  info: Info,
  tip: Lightbulb,
  success: CheckCircle,
  warning: Warning,
  danger: WarningCircle,
} as const;

export const CalloutView = forwardRef<HTMLDivElement, BlockViewProps>(
  function CalloutView({ nodeProps, children, ...htmlAttrs }, ref) {
    const { node, getPos } = nodeProps;
    const kind = normalizeCalloutKind(node.attrs.kind);
    const Icon = CALLOUT_ICONS[kind];
    const labels = useEditorLabels();

    const cycleKind = useEditorEventCallback((view) => {
      const pos = getSafeNodePos(getPos);
      if (!view || pos === null) return;
      const next =
        CALLOUT_KINDS[(CALLOUT_KINDS.indexOf(kind) + 1) % CALLOUT_KINDS.length];
      view.dispatch(
        view.state.tr.setNodeMarkup(pos, undefined, {
          ...node.attrs,
          kind: next,
        }),
      );
    });

    return (
      <div
        ref={ref}
        {...htmlAttrs}
        data-type="callout"
        data-kind={kind}
        data-title={node.attrs.title || undefined}
      >
        <button
          type="button"
          contentEditable={false}
          className="callout-icon"
          aria-label={labels.changeCalloutKind}
          title={labels.changeCalloutKind}
          onMouseDown={(event) => event.preventDefault()}
          onClick={cycleKind}
        >
          <Icon className="size-4" />
        </button>
        <div className="callout-main">
          {node.attrs.title ? (
            <div className="callout-title" contentEditable={false}>
              {node.attrs.title}
            </div>
          ) : null}
          <div data-callout-body="" ref={nodeProps.contentDOMRef}>
            {children}
          </div>
        </div>
      </div>
    );
  },
);

export const ToggleView = forwardRef<HTMLDivElement, BlockViewProps>(
  function ToggleView({ nodeProps, children, ...htmlAttrs }, ref) {
    const { node, getPos } = nodeProps;
    const open = node.attrs.open !== false;
    const labels = useEditorLabels();

    const toggle = useEditorEventCallback((view) => {
      const pos = getSafeNodePos(getPos);
      if (!view || pos === null) return;
      view.dispatch(
        view.state.tr.setNodeMarkup(pos, undefined, {
          ...node.attrs,
          open: !open,
        }),
      );
    });

    return (
      <div
        ref={ref}
        {...htmlAttrs}
        data-type="toggle"
        data-open={open ? "true" : "false"}
      >
        <button
          type="button"
          contentEditable={false}
          className="toggle-chevron"
          aria-expanded={open}
          aria-label={open ? labels.collapseToggle : labels.expandToggle}
          onMouseDown={(event) => event.preventDefault()}
          onClick={toggle}
        >
          <CaretRight className={cn(["size-3.5", open && "rotate-90"])} />
        </button>
        <div className="toggle-content" ref={nodeProps.contentDOMRef}>
          {children}
        </div>
      </div>
    );
  },
);

export function collectHeadings(doc: PMNode) {
  const headings: { pos: number; level: number; text: string }[] = [];
  doc.descendants((child, pos) => {
    if (child.type.name === "heading") {
      const text = child.textContent.trim();
      if (text) headings.push({ pos, level: child.attrs.level, text });
      return false;
    }
    // Headings only appear at block level; skip inline content.
    return !child.isTextblock;
  });
  return headings;
}

export const TableOfContentsView = forwardRef<HTMLElement, BlockViewProps>(
  function TableOfContentsView({ nodeProps: _nodeProps, ...htmlAttrs }, ref) {
    const state = useEditorState();
    const labels = useEditorLabels();
    const headings = collectHeadings(state.doc);
    const minLevel = Math.min(...headings.map((h) => h.level));

    const jumpTo = useEditorEventCallback((view, pos: number) => {
      const dom = view?.nodeDOM(pos);
      if (dom instanceof HTMLElement) {
        dom.scrollIntoView({ behavior: "smooth", block: "start" });
      }
    });

    return (
      <nav
        ref={ref}
        {...htmlAttrs}
        data-type="table-of-contents"
        contentEditable={false}
        aria-label={labels.tableOfContents}
      >
        <div className="toc-title">{labels.tableOfContents}</div>
        {headings.length === 0 ? (
          <p className="toc-empty">{labels.tableOfContentsEmpty}</p>
        ) : (
          <ul>
            {headings.map((heading) => (
              <li
                key={heading.pos}
                style={{ paddingLeft: `${(heading.level - minLevel) * 1}rem` }}
              >
                <button
                  type="button"
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => jumpTo(heading.pos)}
                >
                  {heading.text}
                </button>
              </li>
            ))}
          </ul>
        )}
      </nav>
    );
  },
);
