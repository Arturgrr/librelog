import { describe, expect, it } from "vitest";

import { NO_BACKDROP, outerRect } from "../backdrop/layout";
import {
  addZoom,
  dragSpan,
  editedTime,
  outputSize,
  playable,
  split,
  videoFrame,
  viewport,
  zoomsOnClicks,
} from "./layout";

// The first two are the same cases as `CaptureEditModelTests.swift`.
describe("video layout", () => {
  it("centres the picture inside its padding", () => {
    const frame = videoFrame(
      { width: 1600, height: 1000 },
      { width: 1920, height: 1080 },
      0.1,
    );
    expect(frame.height).toBeCloseTo(864);
    expect(frame.width).toBeCloseTo(1382.4);
    expect(frame.x).toBeCloseTo(268.8);
    expect(frame.y).toBeCloseTo(108);
  });

  it("closes a zoom in, holds and opens again without leaving the picture", () => {
    const zooms = [{ startMs: 1000, endMs: 4000, scale: 2, x: 0.9, y: 0.5 }];
    expect(viewport(zooms, 500).width).toBe(1);
    const held = viewport(zooms, 2500);
    expect(held.width).toBeCloseTo(0.5);
    expect(held.x).toBeCloseTo(0.5);
    expect(held.y).toBeCloseTo(0.25);
    expect(viewport(zooms, 1300).width).toBeCloseTo(1 / 1.5);
    expect(viewport(zooms, 3700).width).toBeCloseTo(1 / 1.5);
  });

  it("plays only what stays", () => {
    const clips = [
      { startMs: 1000, endMs: 2000 },
      { startMs: 5000, endMs: 6000 },
    ];
    expect(playable(clips, 0)).toBe(1000);
    expect(playable(clips, 2000)).toBe(5000);
    expect(playable(clips, 6000)).toBeNull();
    expect(editedTime(clips, 5500)).toBe(1500);
    expect(editedTime(clips, 3000)).toBe(1000);
  });

  it("splits a clip and keeps dragged edges clear of its neighbours", () => {
    const clips = split([{ startMs: 0, endMs: 5000 }], 2000);
    expect(clips).toEqual([
      { startMs: 0, endMs: 2000 },
      { startMs: 2000, endMs: 5000 },
    ]);
    expect(split(clips, 2100)).toBe(clips);
    expect(dragSpan(clips, 1, "start", -900, 5000)).toBe(clips);
    expect(dragSpan(clips, 0, "end", -5000, 5000)[0].endMs).toBe(200);
    expect(dragSpan(clips, 1, "end", 900, 5000)).toBe(clips);
  });

  it("zooms once on clicks made together, and never over another zoom", () => {
    const zooms = zoomsOnClicks(
      [
        { tMs: 2000, x: 0.2, y: 0.2 },
        { tMs: 3000, x: 0.3, y: 0.2 },
        { tMs: 4000, x: 0.9, y: 0.9 },
      ],
      10_000,
    );
    expect(zooms).toHaveLength(2);
    expect(zooms[0]).toMatchObject({ startMs: 1200, endMs: 4500 });
    expect(zooms[0].x).toBeCloseTo(0.25);
    expect(zooms[1]).toMatchObject({ startMs: 4500, endMs: 5500 });
    expect(addZoom(zooms, 2000, 10_000, { x: 0, y: 0 })).toBeNull();
    expect(addZoom(zooms, 6000, 10_000, { x: 0, y: 0 })?.index).toBe(2);
  });

  it("sizes the export by its shape, its lines and what encoders take", () => {
    const edit = { aspect: "auto", backdrop: NO_BACKDROP };
    const video = { width: 2880, height: 1800 };
    expect(outputSize(video, edit, 1080)).toEqual({
      width: 1728,
      height: 1080,
    });
    expect(outputSize(video, { ...edit, aspect: "9:16" }, 1080)).toEqual({
      width: 1080,
      height: 1920,
    });
    expect(outputSize({ width: 5120, height: 2880 }, edit, null)).toEqual({
      width: 3840,
      height: 2160,
    });
  });

  it("grows a screenshot's canvas instead of shrinking the screenshot", () => {
    const inner = { x: 0, y: 0, width: 1000, height: 800 };
    const backdrop = { ...NO_BACKDROP, colors: ["#fff"], padding: 0.1 };
    expect(outerRect(inner, NO_BACKDROP, "1:1")).toBe(inner);
    expect(outerRect(inner, backdrop, "auto")).toEqual({
      x: -100,
      y: -100,
      width: 1200,
      height: 1000,
    });
    expect(outerRect(inner, backdrop, "1:1")).toEqual({
      x: -100,
      y: -200,
      width: 1200,
      height: 1200,
    });
  });
});
