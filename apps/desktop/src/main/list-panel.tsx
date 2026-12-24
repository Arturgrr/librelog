import { useLingui } from "@lingui/react/macro";
import { type PointerEvent, useRef } from "react";

import { cn } from "@anlg/utils";

import {
  clampListWidth,
  DEFAULT_LIST_WIDTH_PX,
  LIST_PANEL_MIN_WIDTH_PX,
  MAX_LIST_WIDTH_PX,
  saveListWidth,
  useListPanel,
} from "./list-panel-store";

import { LeftSidebar } from "~/sidebar";

/** The second column: what the chosen screen lists, beside the content. */
export function ListPanel({ detailOpen }: { detailOpen: boolean }) {
  const { t } = useLingui();
  const width = useListPanel((state) => state.width);
  const closed = useListPanel((state) => state.closed);
  const panelRef = useRef<HTMLDivElement>(null);
  const dragRef = useRef<{ x: number; width: number; next: number } | null>(
    null,
  );
  if (closed) return null;

  // Sized on the element itself while dragging, so the content beside it is
  // laid out again without React rendering it.
  const move = (event: PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag || !panelRef.current) return;
    drag.next = drag.width + event.clientX - drag.x;
    const shown = clampListWidth(drag.next);
    panelRef.current.style.width = `${shown ?? LIST_PANEL_MIN_WIDTH_PX}px`;
    panelRef.current.style.opacity = shown === null ? "0.4" : "";
  };
  const end = () => {
    const drag = dragRef.current;
    if (!drag) return;
    dragRef.current = null;
    if (panelRef.current) panelRef.current.style.opacity = "";
    const next = clampListWidth(drag.next);
    if (next === null) useListPanel.setState({ closed: true });
    else saveListWidth(next);
  };
  const nudge = (by: number) =>
    saveListWidth(clampListWidth(width + by) ?? LIST_PANEL_MIN_WIDTH_PX);

  return (
    <div
      ref={panelRef}
      data-list-panel
      style={{ width }}
      className={cn([
        "border-border-muted relative h-full shrink-0 border-l",
        // A small window has room for one of the two: the open item wins.
        detailOpen && "hidden @[760px]:block",
      ])}
    >
      <LeftSidebar />
      <div
        role="separator"
        aria-orientation="vertical"
        aria-label={t`Resize list`}
        aria-valuemin={LIST_PANEL_MIN_WIDTH_PX}
        aria-valuemax={MAX_LIST_WIDTH_PX}
        aria-valuenow={width}
        tabIndex={0}
        className="focus-visible:bg-ring/40 absolute inset-y-0 -right-1 z-10 w-2 cursor-ew-resize focus-visible:outline-hidden"
        onDoubleClick={() => saveListWidth(DEFAULT_LIST_WIDTH_PX)}
        onKeyDown={(event) => {
          if (event.key === "ArrowLeft") nudge(-16);
          if (event.key === "ArrowRight") nudge(16);
        }}
        onPointerDown={(event) => {
          if (event.button !== 0) return;
          event.preventDefault();
          event.currentTarget.setPointerCapture(event.pointerId);
          dragRef.current = { x: event.clientX, width, next: width };
        }}
        onPointerMove={move}
        onPointerUp={end}
        onPointerCancel={end}
      />
    </div>
  );
}
