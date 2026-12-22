import { useLingui } from "@lingui/react/macro";
import { convertFileSrc } from "@tauri-apps/api/core";
import { useRef, useState } from "react";

import {
  type AreaChoice,
  type AreaFrame,
  type AreaRect,
  commands as capture,
} from "@anlg/plugin-capture";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";
import { cn } from "@anlg/utils";

import { HANDLE_CURSORS } from "../editor/draw";
import {
  contains,
  type Handle,
  handleAt,
  moveRectWithin,
  rectHandles,
  resizeRect,
} from "../editor/geometry";
import {
  dragRect,
  isClick,
  pictureLayout,
  type Point,
  toPicture,
} from "./area-geometry";

async function choose(choice: AreaChoice) {
  try {
    await capture.areaChosen(choice);
  } catch (error) {
    console.error("[capture] area", error);
  }
}

function viewSize() {
  return { width: window.innerWidth, height: window.innerHeight };
}

/** How near a handle the pointer takes it, in the window's pixels. */
const GRIP = 8;

type Drag =
  | { type: "new"; from: Point }
  | { type: "move"; from: Point; base: AreaRect }
  | { type: "resize"; handle: Handle; base: AreaRect };

/**
 * Recording an area on Linux: the frozen screen, full screen, to drag an
 * area on, then move or resize it. Return (or a click before there is one)
 * takes it or the whole screen, Space a window picked in the desktop's
 * dialog, Escape cancels.
 */
export function CaptureAreaScreen() {
  const { t } = useLingui();
  const [frame, setFrame] = useState<AreaFrame | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [hovered, setHovered] = useState("crosshair");
  const [rect, setRect] = useState<AreaRect | null>(null);
  const answered = useRef(false);
  // Whether an area was up when the pointer went down.
  const drawnBefore = useRef(false);

  const answer = (choice: AreaChoice) => {
    if (answered.current) return;
    answered.current = true;
    void choose(choice);
  };

  const record = () => {
    if (rect && frame) {
      answer({ type: "area", ...toPicture(rect, frame.region, viewSize()) });
    } else {
      answer({ type: "whole" });
    }
  };
  const recordRef = useRef(record);
  recordRef.current = record;

  useMountEffect(() => {
    void (async () => {
      const result = await capture.areaFrame();
      if (result.status === "ok" && result.data) setFrame(result.data);
      else answer({ type: "cancel" });
    })();
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") answer({ type: "cancel" });
      else if (event.key === "Enter") recordRef.current();
      else if (event.key === " ") answer({ type: "window" });
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  if (!frame) return <div className="h-screen w-screen bg-black" />;

  const view = viewSize();
  const layout = pictureLayout(
    { width: frame.imageWidth, height: frame.imageHeight },
    frame.region,
    view,
  );
  const picked = rect ? toPicture(rect, frame.region, view) : null;
  const point = (event: React.PointerEvent): Point => ({
    x: event.clientX,
    y: event.clientY,
  });

  const gripAt = (at: Point) =>
    rect ? handleAt(rectHandles(rect, true), at, GRIP) : null;
  const cursorAt = (at: Point) => {
    const grip = gripAt(at);
    if (grip) return HANDLE_CURSORS[grip];
    return rect && contains(rect, at) ? "move" : "crosshair";
  };

  return (
    <div
      className="relative h-screen w-screen overflow-hidden bg-black select-none"
      style={{ cursor: hovered }}
      onPointerDown={(event) => {
        event.currentTarget.setPointerCapture?.(event.pointerId);
        const from = point(event);
        drawnBefore.current = rect !== null;
        const handle = gripAt(from);
        if (rect && handle) setDrag({ type: "resize", handle, base: rect });
        else if (rect && contains(rect, from)) {
          setDrag({ type: "move", from, base: rect });
        } else setDrag({ type: "new", from });
      }}
      onPointerMove={(event) => {
        const at = point(event);
        if (!drag) return setHovered(cursorAt(at));
        if (drag.type === "new") return setRect(dragRect(drag.from, at));
        if (drag.type === "resize") {
          return setRect(resizeRect(drag.base, drag.handle, at));
        }
        setRect(
          moveRectWithin(
            drag.base,
            at.x - drag.from.x,
            at.y - drag.from.y,
            view.width,
            view.height,
          ),
        );
      }}
      onPointerUp={(event) => {
        if (!drag) return;
        setDrag(null);
        if (drag.type !== "new") return;
        const drawn = dragRect(drag.from, point(event));
        if (!isClick(drawn)) return setRect(drawn);
        // A click outside an area only lets go of it.
        if (rect && drawnBefore.current) setRect(null);
        else answer({ type: "whole" });
      }}
    >
      <img
        src={convertFileSrc(frame.imagePath)}
        alt=""
        draggable={false}
        className="pointer-events-none absolute max-w-none"
        style={layout}
      />
      {rect ? (
        <div
          className="pointer-events-none absolute outline outline-1 outline-white"
          style={{
            left: rect.x,
            top: rect.y,
            width: rect.width,
            height: rect.height,
            boxShadow: "0 0 0 100vmax rgb(0 0 0 / 0.45)",
          }}
        >
          {!drag &&
            rectHandles(rect, true).map(({ handle, point }) => (
              <span
                key={handle}
                className="absolute size-2.5 -translate-1/2 rounded-full border border-black/40 bg-white"
                style={{ left: point.x - rect.x, top: point.y - rect.y }}
              />
            ))}
          {picked && (
            <span className="absolute -bottom-7 left-0 rounded bg-black/75 px-1.5 py-0.5 text-xs whitespace-nowrap text-white tabular-nums">
              {picked.width} × {picked.height}
            </span>
          )}
        </div>
      ) : (
        <div className="pointer-events-none absolute inset-0 bg-black/45" />
      )}
      <div
        className="absolute top-6 left-1/2 flex -translate-x-1/2 flex-col items-center gap-2"
        // Its buttons work without starting a drag.
        onPointerDown={(event) => event.stopPropagation()}
        onPointerUp={(event) => event.stopPropagation()}
      >
        <p className="pointer-events-none rounded-full bg-black/75 px-4 py-2 text-sm text-white">
          {frame.hint}
        </p>
        <div className="flex gap-2">
          {(
            [
              rect
                ? (["area", t`Record this area`] as const)
                : (["whole", t`Record whole screen`] as const),
              ["window", t`Pick a window`],
              ["cancel", t`Cancel`],
            ] as const
          ).map(([type, label]) => (
            <button
              key={type}
              type="button"
              className={cn([
                "cursor-pointer rounded-full px-4 py-1.5 text-sm text-white",
                "bg-black/75 hover:bg-black/90",
              ])}
              onClick={() => (type === "area" ? record() : answer({ type }))}
            >
              {label}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
