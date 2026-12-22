import type { Backdrop } from "@anlg/plugin-capture";

import type { Rect } from "../editor/model";

export type Size = { width: number; height: number };

export const NO_BACKDROP: Backdrop = {
  colors: [],
  angle: 135,
  image: null,
  padding: 0,
  radius: 0,
  shadow: 0,
};

/** What a background starts with around the picture. */
export const BACKDROP_START = { padding: 0.08, radius: 0.03, shadow: 0.6 };

export const GRADIENTS: string[][] = [
  ["#6366f1", "#ec4899"],
  ["#0ea5e9", "#6366f1"],
  ["#14b8a6", "#3b82f6"],
  ["#22c55e", "#0ea5e9"],
  ["#f59e0b", "#ef4444"],
  ["#f97316", "#db2777"],
  ["#fde68a", "#fca5a5"],
  ["#c4b5fd", "#fbcfe8"],
  ["#bae6fd", "#ddd6fe"],
  ["#1e293b", "#475569"],
  ["#312e81", "#7e22ce", "#db2777"],
  ["#064e3b", "#0f766e", "#67e8f9"],
];

export const PLAIN = [
  "#ffffff",
  "#e5e7eb",
  "#6b7280",
  "#111827",
  "#000000",
  "#ef4444",
  "#f59e0b",
  "#22c55e",
  "#3b82f6",
  "#8b5cf6",
];

export const ASPECTS = [
  "auto",
  "16:9",
  "4:3",
  "1:1",
  "4:5",
  "9:16",
  "21:9",
] as const;

// The full shadow, as `CaptureEdit` in the Mac's exporter draws it.
export const SHADOW = { blur: 0.06, drop: 0.02, alpha: 0.6 };

export function hasBackdrop(backdrop: Backdrop) {
  return backdrop.colors.length > 0 || !!backdrop.image;
}

/** Width over height; null for the picture's own shape. */
export function aspectRatio(aspect: string): number | null {
  const [width, height] = aspect.split(":").map(Number);
  return width > 0 && height > 0 ? width / height : null;
}

/** The smallest box of shape `aspect` that holds `size`. */
export function shaped(size: Size, aspect: string): Size {
  const ratio = aspectRatio(aspect);
  if (!ratio) return size;
  return ratio > size.width / size.height
    ? { width: size.height * ratio, height: size.height }
    : { width: size.width, height: size.width / ratio };
}

/**
 * The picture and its background around `inner`, which keeps its pixels:
 * the output grows instead.
 */
export function outerRect(
  inner: Rect,
  backdrop: Backdrop,
  aspect: string,
): Rect {
  if (!hasBackdrop(backdrop)) return inner;
  const share = Math.min(Math.max(backdrop.padding, 0), 0.4);
  const pad =
    (share * Math.min(inner.width, inner.height)) /
    Math.max(1 - 2 * share, 0.2);
  let size = shaped(
    { width: inner.width + 2 * pad, height: inner.height + 2 * pad },
    aspect,
  );
  size = { width: Math.round(size.width), height: Math.round(size.height) };
  return {
    x: Math.round(inner.x - (size.width - inner.width) / 2),
    y: Math.round(inner.y - (size.height - inner.height) / 2),
    ...size,
  };
}

/** The ends of a CSS gradient at `angle` over `size`. */
export function gradientEnds(angle: number, size: Size) {
  const radians = (angle * Math.PI) / 180;
  const dx = Math.sin(radians);
  const dy = -Math.cos(radians);
  const half = (Math.abs(size.width * dx) + Math.abs(size.height * dy)) / 2;
  const x = size.width / 2;
  const y = size.height / 2;
  return {
    from: { x: x - dx * half, y: y - dy * half },
    to: { x: x + dx * half, y: y + dy * half },
  };
}

export function cssBackground(
  backdrop: Pick<Backdrop, "colors" | "angle">,
): string {
  const [first] = backdrop.colors;
  if (!first) return "transparent";
  return backdrop.colors.length === 1
    ? first
    : `linear-gradient(${backdrop.angle}deg, ${backdrop.colors.join(", ")})`;
}
