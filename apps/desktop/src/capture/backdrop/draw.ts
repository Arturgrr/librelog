import type { Backdrop } from "@anlg/plugin-capture";

import type { Ctx, Source } from "../editor/draw";
import { sourceSize } from "../editor/draw";
import type { Rect } from "../editor/model";
import { gradientEnds, SHADOW } from "./layout";

function roundedPath(ctx: Ctx, rect: Rect, radius: number) {
  ctx.beginPath();
  ctx.roundRect(rect.x, rect.y, rect.width, rect.height, radius);
}

/**
 * Draws the background in `outer` with the shadow of `inner`, then `picture`
 * inside `inner`'s rounded corners. `pixels` is how many canvas pixels a unit
 * is: shadows ignore the canvas' transform.
 */
export function drawOnBackdrop(
  ctx: Ctx,
  {
    outer,
    inner,
    backdrop,
    image,
    pixels,
  }: {
    outer: Rect;
    inner: Rect;
    backdrop: Backdrop;
    image: Source | null;
    pixels: number;
  },
  picture: () => void,
) {
  const radius =
    Math.min(Math.max(backdrop.radius, 0), 0.5) *
    Math.min(inner.width, inner.height);
  ctx.save();
  ctx.beginPath();
  ctx.rect(outer.x, outer.y, outer.width, outer.height);
  ctx.clip();
  if (backdrop.image && image) {
    const size = sourceSize(image);
    const fill = Math.max(outer.width / size.width, outer.height / size.height);
    const width = size.width * fill;
    const height = size.height * fill;
    ctx.drawImage(
      image,
      outer.x + (outer.width - width) / 2,
      outer.y + (outer.height - height) / 2,
      width,
      height,
    );
  } else {
    const { from, to } = gradientEnds(backdrop.angle, outer);
    const [first = "#000000"] = backdrop.colors;
    if (backdrop.colors.length > 1) {
      const gradient = ctx.createLinearGradient(
        outer.x + from.x,
        outer.y + from.y,
        outer.x + to.x,
        outer.y + to.y,
      );
      backdrop.colors.forEach((color, index) =>
        gradient.addColorStop(index / (backdrop.colors.length - 1), color),
      );
      ctx.fillStyle = gradient;
    } else {
      ctx.fillStyle = first;
    }
    ctx.fillRect(outer.x, outer.y, outer.width, outer.height);
  }
  if (backdrop.shadow > 0) {
    const side = Math.min(outer.width, outer.height) * pixels;
    ctx.save();
    ctx.shadowColor = `rgba(0, 0, 0, ${Math.min(backdrop.shadow, 1) * SHADOW.alpha})`;
    ctx.shadowBlur = side * SHADOW.blur;
    ctx.shadowOffsetY = side * SHADOW.drop;
    ctx.fillStyle = "#000000";
    roundedPath(ctx, inner, radius);
    ctx.fill();
    ctx.restore();
  }
  roundedPath(ctx, inner, radius);
  ctx.clip();
  picture();
  ctx.restore();
}
