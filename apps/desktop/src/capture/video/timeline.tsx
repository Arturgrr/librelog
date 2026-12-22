import { useLingui } from "@lingui/react/macro";
import { useRef } from "react";

import type { VideoEdit } from "@anlg/plugin-capture";
import { MagnifyingGlassPlus } from "@anlg/ui/components/icons";
import { cn } from "@anlg/utils";

import type { Selection, VideoEditorState } from "./use-video-editor";

export function clock(ms: number) {
  const tenths = Math.floor(Math.max(ms, 0) / 100);
  const seconds = Math.floor(tenths / 10);
  const minutes = Math.floor(seconds / 60);
  return `${minutes}:${String(seconds % 60).padStart(2, "0")}.${tenths % 10}`;
}

/** A round step that leaves at most about ten marks. */
function rulerStep(duration: number) {
  const steps = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600];
  const wanted = duration / 10_000;
  return (steps.find((step) => step >= wanted) ?? 7200) * 1000;
}

/**
 * The whole recording from left to right: the parts that stay, what was cut
 * between them, and the zooms.
 */
export function Timeline({ editor }: { editor: VideoEditorState }) {
  const { t } = useLingui();
  const tracks = useRef<HTMLDivElement>(null);
  const { duration, edit, time, selection, project } = editor;
  const grab = useRef<{
    base: VideoEdit;
    which: NonNullable<Selection>;
    part: "start" | "end" | "all";
    from: number;
  } | null>(null);

  if (duration <= 0) return <div className="h-32 shrink-0" />;

  const at = (clientX: number) => {
    const rect = tracks.current?.getBoundingClientRect();
    if (!rect || rect.width === 0) return 0;
    return (
      Math.min(Math.max((clientX - rect.left) / rect.width, 0), 1) * duration
    );
  };
  const place = (startMs: number, endMs: number) => ({
    left: `${(startMs / duration) * 100}%`,
    width: `${((endMs - startMs) / duration) * 100}%`,
  });
  const scrub = (event: React.PointerEvent) => {
    editor.pause();
    editor.seek(at(event.clientX));
  };

  const span = (
    track: "clips" | "zooms",
    index: number,
    { startMs, endMs }: { startMs: number; endMs: number },
    label: string,
    children?: React.ReactNode,
  ) => {
    const chosen = selection?.track === track && selection.index === index;
    const start =
      (part: "start" | "end" | "all") => (event: React.PointerEvent) => {
        event.stopPropagation();
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture?.(event.pointerId);
        const which = { track, index };
        editor.select(which);
        if (track === "clips" && part === "all")
          return editor.seek(at(event.clientX));
        editor.pause();
        // What it closes in on shows, to aim it.
        if (track === "zooms" && (time <= startMs || time >= endMs)) {
          editor.seek((startMs + endMs) / 2);
        }
        grab.current = { base: edit, which, part, from: at(event.clientX) };
      };
    const move = (event: React.PointerEvent) => {
      const held = grab.current;
      if (!held) return;
      editor.drag(
        held.base,
        held.which,
        held.part,
        at(event.clientX) - held.from,
      );
    };
    const end = () => {
      if (!grab.current) return;
      grab.current = null;
      editor.settle();
    };
    const handlers = {
      onPointerMove: move,
      onPointerUp: end,
      onPointerCancel: end,
    };
    return (
      <div
        key={index}
        role="button"
        tabIndex={0}
        aria-label={label}
        aria-pressed={chosen}
        onFocus={() => editor.select({ track, index })}
        onPointerDown={start("all")}
        {...handlers}
        className={cn([
          "absolute inset-y-0 flex items-center justify-center overflow-hidden rounded-md text-xs outline-none",
          track === "clips"
            ? "text-foreground bg-blue-500/25"
            : "text-foreground cursor-grab bg-violet-500/35",
          chosen &&
            (track === "clips"
              ? "ring-2 ring-blue-500 ring-inset"
              : "ring-2 ring-violet-500 ring-inset"),
        ])}
        style={place(startMs, endMs)}
      >
        <span className="pointer-events-none flex items-center gap-1 truncate px-3">
          {children}
        </span>
        {(["start", "end"] as const).map((part) => (
          <span
            key={part}
            onPointerDown={start(part)}
            {...handlers}
            className={cn([
              "absolute inset-y-0 flex w-2 cursor-ew-resize items-center justify-center",
              track === "clips" ? "bg-blue-500/60" : "bg-violet-500/60",
              part === "start" ? "left-0" : "right-0",
            ])}
          >
            <span className="h-3 w-px bg-white/90" />
          </span>
        ))}
      </div>
    );
  };

  const step = rulerStep(duration);
  const marks = Array.from(
    { length: Math.floor(duration / step) + 1 },
    (_, index) => index * step,
    // One at the very end would stick out.
  ).filter((ms) => ms <= duration * 0.96);

  return (
    <div className="border-border bg-layer-1 shrink-0 border-t px-5 pt-2 pb-4 select-none">
      <div
        ref={tracks}
        className="relative flex touch-none flex-col gap-1.5"
        onPointerDown={(event) => {
          event.currentTarget.setPointerCapture?.(event.pointerId);
          editor.select(null);
          scrub(event);
        }}
        onPointerMove={(event) => {
          if (event.buttons & 1 && !grab.current) scrub(event);
        }}
      >
        <div className="text-muted-foreground relative h-4 text-[10px] tabular-nums">
          {marks.map((ms) => (
            <span
              key={ms}
              className="absolute top-0"
              style={{ left: `${(ms / duration) * 100}%` }}
            >
              {clock(ms).replace(/\.\d$/u, "")}
            </span>
          ))}
        </div>
        <div className="bg-layer-3 relative h-11 rounded-md">
          {edit.clips.map((clip, index) =>
            span(
              "clips",
              index,
              clip,
              t`Part ${index + 1}`,
              clock(clip.endMs - clip.startMs),
            ),
          )}
        </div>
        <div className="bg-layer-3 relative h-8 rounded-md">
          {project.clicks.map((click) => (
            <span
              key={`${click.tMs}-${click.x}`}
              className="bg-muted-foreground/50 pointer-events-none absolute top-1/2 size-1 -translate-1/2 rounded-full"
              style={{ left: `${(click.tMs / duration) * 100}%` }}
            />
          ))}
          {edit.zooms.map((zoom, index) =>
            span(
              "zooms",
              index,
              zoom,
              t`Zoom ${index + 1}`,
              <>
                <MagnifyingGlassPlus className="size-3 shrink-0" />
                {`${zoom.scale.toFixed(1)}×`}
              </>,
            ),
          )}
        </div>
        <div
          aria-hidden
          className="pointer-events-none absolute inset-y-0 w-px bg-red-500"
          style={{ left: `${(time / duration) * 100}%` }}
        >
          <span className="absolute top-0 left-1/2 size-2.5 -translate-x-1/2 rounded-full bg-red-500" />
        </div>
      </div>
    </div>
  );
}
