// The video editor's sums. The Mac's exporter (`CaptureEditModel.swift`)
// does the same ones, and both are tested with the same numbers, so the
// preview shows what the export writes.

import type {
  VideoClick,
  VideoClip,
  VideoEdit,
  VideoZoom,
} from "@anlg/plugin-capture";

import {
  hasBackdrop,
  NO_BACKDROP,
  shaped,
  type Size,
} from "../backdrop/layout";
import type { Rect } from "../editor/model";

/** How long a zoom takes to close in, and to open again. */
const RAMP = 600;
/** The shortest clip or zoom that can be left. */
export const SHORTEST = 200;
/** Encoders' limit for a side: 4K. */
const LONGEST_SIDE = 3840;

export function emptyEdit(durationMs: number): VideoEdit {
  return {
    clips: [{ startMs: 0, endMs: durationMs }],
    zooms: [],
    backdrop: NO_BACKDROP,
    muted: false,
    aspect: "auto",
    volumes: { sound: 1, microphone: 1, system: 1 },
    camera: null,
    cameraHidden: false,
    showClicks: false,
    showKeys: false,
  };
}

export function videoFrame(video: Size, output: Size, padding: number): Rect {
  const inset =
    Math.min(Math.max(padding, 0), 0.4) * Math.min(output.width, output.height);
  const fit = Math.min(
    (output.width - 2 * inset) / video.width,
    (output.height - 2 * inset) / video.height,
  );
  const width = video.width * fit;
  const height = video.height * fit;
  return {
    x: (output.width - width) / 2,
    y: (output.height - height) / 2,
    width,
    height,
  };
}

export function ease(value: number) {
  const t = Math.min(Math.max(value, 0), 1);
  return t * t * (3 - 2 * t);
}

function amount(zoom: VideoZoom, ms: number) {
  if (ms <= zoom.startMs || ms >= zoom.endMs) return 0;
  const ramp = Math.min(RAMP, (zoom.endMs - zoom.startMs) / 2);
  return ease(Math.min((ms - zoom.startMs) / ramp, (zoom.endMs - ms) / ramp));
}

/** The part of the picture that shows at `ms`, 0 to 1 from its corner. */
export function viewport(zooms: VideoZoom[], ms: number): Rect {
  const zoom = zooms.find((zoom) => ms > zoom.startMs && ms < zoom.endMs);
  if (!zoom) return { x: 0, y: 0, width: 1, height: 1 };
  const scale =
    1 + (Math.min(Math.max(zoom.scale, 1), 5) - 1) * amount(zoom, ms);
  const side = 1 / scale;
  const start = (focus: number) =>
    Math.min(Math.max(focus - side / 2, 0), 1 - side);
  return { x: start(zoom.x), y: start(zoom.y), width: side, height: side };
}

export function editedDuration(clips: VideoClip[]) {
  return clips.reduce((sum, clip) => sum + clip.endMs - clip.startMs, 0);
}

/** How far into the edited movie the original's `ms` is. */
export function editedTime(clips: VideoClip[], ms: number) {
  let before = 0;
  for (const clip of clips) {
    if (ms < clip.startMs) return before;
    if (ms <= clip.endMs) return before + ms - clip.startMs;
    before += clip.endMs - clip.startMs;
  }
  return before;
}

/**
 * Where playing goes on from `ms`: there, or the next part that stays;
 * null past the last one.
 */
export function playable(clips: VideoClip[], ms: number): number | null {
  for (const clip of clips) {
    if (ms < clip.startMs) return clip.startMs;
    if (ms < clip.endMs) return ms;
  }
  return null;
}

/** Cuts the clip under `ms` in two; the same clips when there is no room. */
export function split(clips: VideoClip[], ms: number): VideoClip[] {
  const index = clips.findIndex(
    (clip) => ms - clip.startMs >= SHORTEST && clip.endMs - ms >= SHORTEST,
  );
  if (index < 0) return clips;
  return [
    ...clips.slice(0, index),
    { startMs: clips[index].startMs, endMs: ms },
    { startMs: ms, endMs: clips[index].endMs },
    ...clips.slice(index + 1),
  ];
}

type Span = { startMs: number; endMs: number };

/**
 * `spans[index]` with an edge, or all of it, moved by `by`: within the movie,
 * clear of its neighbours and no shorter than [`SHORTEST`].
 */
export function dragSpan<T extends Span>(
  spans: T[],
  index: number,
  part: "start" | "end" | "all",
  by: number,
  duration: number,
): T[] {
  const span = spans[index];
  const low = spans[index - 1]?.endMs ?? 0;
  const high = spans[index + 1]?.startMs ?? duration;
  const clamp = (value: number, min: number, max: number) =>
    Math.min(Math.max(value, min), Math.max(min, max));
  let { startMs, endMs } = span;
  if (part === "start") {
    startMs = clamp(startMs + by, low, endMs - SHORTEST);
  } else if (part === "end") {
    endMs = clamp(endMs + by, startMs + SHORTEST, high);
  } else {
    const length = endMs - startMs;
    startMs = clamp(startMs + by, low, high - length);
    endMs = startMs + length;
  }
  if (startMs === span.startMs && endMs === span.endMs) return spans;
  return spans.map((other, at) =>
    at === index ? { ...other, startMs, endMs } : other,
  );
}

/** A zoom of `length` at `ms`, or none where another one is in the way. */
export function addZoom(
  zooms: VideoZoom[],
  ms: number,
  duration: number,
  focus: { x: number; y: number },
): { zooms: VideoZoom[]; index: number } | null {
  if (zooms.some((zoom) => ms >= zoom.startMs && ms < zoom.endMs)) return null;
  const next = zooms.find((zoom) => zoom.startMs > ms)?.startMs ?? duration;
  const before = zooms.reduce(
    (last, zoom) => (zoom.endMs <= ms ? zoom.endMs : last),
    0,
  );
  const endMs = Math.min(ms + 2500, next);
  const startMs = Math.max(Math.min(ms, endMs - 1000), before);
  if (endMs - startMs < SHORTEST) return null;
  const added = { startMs, endMs, scale: 2, ...focus };
  const all = [...zooms, added].sort((a, b) => a.startMs - b.startMs);
  return { zooms: all, index: all.indexOf(added) };
}

/** Clicks this close in time belong to one zoom. */
const TOGETHER = 2500;
/** And this close on the picture. */
const NEAR = 0.3;

/**
 * Zooms on where the user clicked: each starts a little before its first
 * click and stays a moment after its last.
 */
export function zoomsOnClicks(
  clicks: VideoClick[],
  duration: number,
): VideoZoom[] {
  const groups: VideoClick[][] = [];
  for (const click of [...clicks].sort((a, b) => a.tMs - b.tMs)) {
    const last: VideoClick[] | undefined = groups[groups.length - 1];
    const previous = last?.[last.length - 1];
    if (
      last &&
      previous &&
      click.tMs - previous.tMs < TOGETHER &&
      Math.hypot(click.x - last[0].x, click.y - last[0].y) < NEAR
    ) {
      last.push(click);
    } else {
      groups.push([click]);
    }
  }
  const zooms: VideoZoom[] = [];
  for (const group of groups) {
    const free = zooms[zooms.length - 1]?.endMs ?? 0;
    const startMs = Math.max(group[0].tMs - 800, free, 0);
    const endMs = Math.min(group[group.length - 1].tMs + 1500, duration);
    if (endMs - startMs < 1000) continue;
    const mean = (axis: "x" | "y") =>
      group.reduce((sum, click) => sum + click[axis], 0) / group.length;
    zooms.push({ startMs, endMs, scale: 1.8, x: mean("x"), y: mean("y") });
  }
  return zooms;
}

/** The export's pixels: even sides, `height` lines at most, never grown. */
export function outputSize(
  video: Size,
  edit: Pick<VideoEdit, "aspect" | "backdrop">,
  maxHeight: number | null,
): Size {
  const size = shaped(video, edit.aspect);
  // A tall movie's "1080p" is its shorter side.
  const short = Math.min(size.width, size.height);
  const factor = Math.min(
    1,
    maxHeight ? maxHeight / short : 1,
    LONGEST_SIDE / Math.max(size.width, size.height),
  );
  const even = (value: number) =>
    Math.max(Math.round((value * factor) / 2) * 2, 2);
  return { width: even(size.width), height: even(size.height) };
}

export function framePadding(edit: Pick<VideoEdit, "backdrop">) {
  return hasBackdrop(edit.backdrop) ? edit.backdrop.padding : 0;
}
