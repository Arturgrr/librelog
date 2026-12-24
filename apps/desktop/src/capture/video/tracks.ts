// What a recording kept beside its movie, as the preview shows it. The Mac's
// exporter (`CaptureTracks.swift`) does the same sums, and both are tested
// with the same numbers, so the preview shows what the export writes.

import type {
  CameraMove,
  CameraPlace,
  VideoClick,
  VideoEdit,
  VideoKeyPress,
  VideoParts,
  VideoVolumes,
} from "@anlg/plugin-capture";

import type { Size } from "../backdrop/layout";
import { ease } from "./layout";

const CLICK_MS = 500;
const RING_RADIUS = { from: 0.012, to: 0.034 };
/** Shares of the picture's shorter side, and how dark things are. */
export const RING = { line: 0.005, alpha: 0.9, edge: 0.4 };
const KEYS_MS = 1400;
const KEYS_FADE_MS = 250;
/** Padding and corners are shares of the letters' size. */
export const KEYS = {
  size: 0.045,
  padding: 0.45,
  radius: 0.4,
  below: 0.06,
  alpha: 0.72,
};

/** The clicks that show at `ms` and how far through each is, 0 to 1. */
export function clicksAt(clicks: VideoClick[], ms: number) {
  return clicks.flatMap((click) => {
    const age = ms - click.tMs;
    return age >= 0 && age < CLICK_MS
      ? [{ click, progress: age / CLICK_MS }]
      : [];
  });
}

export function clickRadius(progress: number) {
  return (
    RING_RADIUS.from + (RING_RADIUS.to - RING_RADIUS.from) * ease(progress)
  );
}

/** The last shortcut before `ms` while it shows, and its opacity. */
export function keysAt(presses: VideoKeyPress[], ms: number) {
  const last = [...presses].reverse().find((press) => press.tMs <= ms);
  const left = last ? last.tMs + KEYS_MS - ms : 0;
  return last && left > 0
    ? { keys: last.keys, alpha: Math.min(left / KEYS_FADE_MS, 1) }
    : null;
}

/** Where the camera is at `ms`: where the edit put it, else as recorded. */
export function cameraAt(
  moves: CameraMove[],
  fixed: CameraPlace | null,
  ms: number,
): CameraPlace | null {
  if (fixed) return fixed;
  return (
    ([...moves].reverse().find((move) => move.tMs <= ms) ?? moves[0])?.place ??
    null
  );
}

export type SoundTrack = keyof VideoVolumes;

/** The sounds that can be set apart: one for a recording without them. */
export function soundTracks(parts: VideoParts): SoundTrack[] {
  return parts.microphone && parts.system
    ? ["microphone", "system"]
    : ["sound"];
}

export function volumeOf(edit: VideoEdit, track: SoundTrack) {
  return edit.muted ? 0 : edit.volumes[track];
}

/** With all the sound off, only the track that is turned up comes back. */
export function withVolume(
  edit: VideoEdit,
  track: SoundTrack,
  volume: number,
): VideoEdit {
  const base = edit.muted
    ? { sound: 0, microphone: 0, system: 0 }
    : edit.volumes;
  return { ...edit, muted: false, volumes: { ...base, [track]: volume } };
}

const SHAPES = {
  circle: { aspect: 1, radius: 0.5 },
  rounded: { aspect: 1, radius: 0.18 },
  square: { aspect: 1, radius: 0 },
  wide: { aspect: 16 / 9, radius: 0.1 },
};
export type CameraShape = keyof typeof SHAPES;

export function cameraShape(place: CameraPlace, picture: Size): CameraShape {
  const aspect =
    (place.width * picture.width) / (place.height * picture.height);
  if (aspect > 1.3) return "wide";
  if (place.radius > 0.4) return "circle";
  return place.radius > 0.05 ? "rounded" : "square";
}

const SMALLEST = 0.08;
export const LARGEST = 0.9;

function inside(place: CameraPlace): CameraPlace {
  const fit = (start: number, length: number) =>
    Math.min(Math.max(start, 0), Math.max(1 - length, 0));
  return {
    ...place,
    x: fit(place.x, place.width),
    y: fit(place.y, place.height),
  };
}

export function moveCamera(place: CameraPlace, dx: number, dy: number) {
  return inside({ ...place, x: place.x + dx, y: place.y + dy });
}

/**
 * The camera with another `height` (a share of the picture's) or shape,
 * around the same centre and never over the picture's edges.
 */
export function resizeCamera(
  place: CameraPlace,
  picture: Size,
  change: { height?: number; shape?: CameraShape },
): CameraPlace {
  const { aspect, radius } =
    SHAPES[change.shape ?? cameraShape(place, picture)];
  const tallest = Math.min(
    LARGEST,
    (LARGEST * picture.width) / (aspect * picture.height),
  );
  const height = Math.min(
    Math.max(change.height ?? place.height, SMALLEST),
    tallest,
  );
  const width = (height * aspect * picture.height) / picture.width;
  return inside({
    x: place.x + (place.width - width) / 2,
    y: place.y + (place.height - height) / 2,
    width,
    height,
    radius: change.shape ? radius : place.radius,
  });
}
