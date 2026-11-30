import {
  autoUpdate,
  computePosition,
  flip,
  limitShift,
  offset,
  shift,
  type VirtualElement,
} from "@floating-ui/dom";
import {
  useEditorEffect,
  useEditorEventCallback,
  useEditorEventListener,
  useEditorState,
} from "@handlewithcare/react-prosemirror";
import type { Node as PMNode } from "prosemirror-model";
import type { EditorState } from "prosemirror-state";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";

import { cn } from "@anlg/utils";

export type SlashPrompt = { id: string; name: string; text: string };

type PromptCommandState = { query: string; from: number; to: number };

/** "/query" typed at the very start of the message, before any space. */
export function findPromptCommand(
  state: EditorState,
): PromptCommandState | null {
  const { $from } = state.selection;
  if (!state.selection.empty || $from.depth !== 1 || $from.index(0) !== 0) {
    return null;
  }
  const textBefore = $from.parent.textBetween(
    0,
    $from.parentOffset,
    undefined,
    "￼",
  );
  if (!textBefore.startsWith("/")) return null;
  const query = textBefore.slice(1);
  if (/\s/.test(query)) return null;
  return { query, from: $from.start(), to: $from.pos };
}

/** Prompts whose name starts with the query first, then those that hold it. */
export function matchPrompts(
  query: string,
  prompts: readonly SlashPrompt[],
): SlashPrompt[] {
  const needle = query.toLowerCase();
  const starts = prompts.filter((prompt) =>
    prompt.name.toLowerCase().startsWith(needle),
  );
  const contains = prompts.filter(
    (prompt) =>
      !prompt.name.toLowerCase().startsWith(needle) &&
      prompt.name.toLowerCase().includes(needle),
  );
  return [...starts, ...contains];
}

function promptContent(state: EditorState, text: string): PMNode[] {
  const { schema } = state;
  return text
    .trim()
    .split("\n")
    .flatMap((line, index) => [
      ...(index > 0 && schema.nodes.hardBreak
        ? [schema.nodes.hardBreak.create()]
        : []),
      ...(line ? [schema.text(line)] : []),
    ]);
}

/**
 * Saved prompts offered while the message starts with "/". Choosing one
 * puts its text in the message for review before sending.
 */
export function PromptCommandMenu({
  prompts,
  activeRef,
}: {
  prompts: readonly SlashPrompt[];
  activeRef: { current: boolean };
}) {
  const popupRef = useRef<HTMLDivElement>(null);
  const cleanupRef = useRef<(() => void) | null>(null);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [dismissedFrom, setDismissedFrom] = useState<number | null>(null);

  const editorState = useEditorState();
  const command = editorState ? findPromptCommand(editorState) : null;
  const dismissed = command !== null && dismissedFrom === command.from;
  const items =
    command && !dismissed ? matchPrompts(command.query, prompts) : [];
  const active = items.length > 0;
  activeRef.current = active;
  useEffect(
    () => () => {
      activeRef.current = false;
    },
    [activeRef],
  );

  if (!active && selectedIndex !== 0) {
    setSelectedIndex(0);
  }
  if (command === null && dismissedFrom !== null) {
    setDismissedFrom(null);
  }

  const choose = useEditorEventCallback((view, prompt: SlashPrompt) => {
    if (!view || !command) return;
    view.dispatch(
      view.state.tr.replaceWith(
        command.from,
        command.to,
        promptContent(view.state, prompt.text),
      ),
    );
    view.focus();
  });

  useEditorEventListener("keydown", (_view, event) => {
    if (!active) return false;

    if (event.key === "Escape") {
      event.preventDefault();
      if (command) setDismissedFrom(command.from);
      return true;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      setSelectedIndex((prev) => (prev + items.length - 1) % items.length);
      return true;
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setSelectedIndex((prev) => (prev + 1) % items.length);
      return true;
    }
    if (event.key === "Enter" || event.key === "Tab") {
      event.preventDefault();
      const item = items[selectedIndex];
      if (item) choose(item);
      return true;
    }
    return false;
  });

  useEditorEffect((view) => {
    if (!view || !active || !command) {
      cleanupRef.current?.();
      cleanupRef.current = null;
      return;
    }

    const popup = popupRef.current;
    if (!popup) return;

    const coords = view.coordsAtPos(command.from);
    const referenceEl: VirtualElement = {
      getBoundingClientRect: () =>
        new DOMRect(coords.left, coords.top, 0, coords.bottom - coords.top),
    };
    const update = () => {
      void computePosition(referenceEl, popup, {
        placement: "top-start",
        middleware: [offset(4), flip(), shift({ limiter: limitShift() })],
      }).then(({ x, y }) => {
        Object.assign(popup.style, { left: `${x}px`, top: `${y}px` });
      });
    };

    cleanupRef.current?.();
    cleanupRef.current = autoUpdate(referenceEl, popup, update);
    update();
  });

  if (!active) return null;

  return createPortal(
    <div
      ref={popupRef}
      role="listbox"
      data-editor-escape-consumer
      className={cn([
        "absolute z-50 max-h-64 w-[280px]",
        "bg-layer-1 text-foreground overflow-y-auto rounded-md p-0.5",
        "shadow-floating text-sm",
      ])}
      style={{ top: 0, left: 0 }}
    >
      {items.map((item, index) => (
        <button
          key={item.id}
          type="button"
          role="option"
          aria-selected={index === selectedIndex}
          className={cn([
            "flex w-full flex-col items-start gap-0.5 rounded-sm px-3 py-1.5 text-left",
            "cursor-pointer border-none bg-transparent outline-none",
            index === selectedIndex && "bg-hover",
          ])}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => choose(item)}
          onMouseEnter={() => setSelectedIndex(index)}
        >
          <span className="text-foreground text-sm leading-4 font-medium">
            /{item.name}
          </span>
          <span className="text-muted-foreground w-full truncate text-xs">
            {item.text}
          </span>
        </button>
      ))}
    </div>,
    document.body,
  );
}
