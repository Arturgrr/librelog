import { describe, expect, test } from "vitest";

import { emptyEdit } from "./layout";
import {
  cameraAt,
  cameraShape,
  clickRadius,
  clicksAt,
  keysAt,
  moveCamera,
  resizeCamera,
  soundTracks,
  volumeOf,
  withVolume,
} from "./tracks";

// The first two cases are the ones of `CaptureTracksTests.swift`.
describe("a recording's tracks", () => {
  test("a click's ring opens and a shortcut's caption fades", () => {
    const clicks = [
      { tMs: 1000, x: 0.5, y: 0.5 },
      { tMs: 1200, x: 0, y: 1 },
    ];
    expect(clicksAt(clicks, 900)).toEqual([]);
    expect(clicksAt(clicks, 1250).map(({ progress }) => progress)).toEqual([
      0.5, 0.1,
    ]);
    expect(clicksAt(clicks, 1500).map(({ click }) => click.x)).toEqual([0]);
    expect(clickRadius(0.5)).toBeCloseTo(0.023, 4);

    const keys = [
      { tMs: 1000, keys: ["⌘", "C"] },
      { tMs: 2000, keys: ["⌘", "V"] },
    ];
    expect(keysAt(keys, 999)).toBeNull();
    expect(keysAt(keys, 1500)?.keys).toEqual(["⌘", "C"]);
    expect(keysAt(keys, 2000)?.keys).toEqual(["⌘", "V"]);
    expect(keysAt(keys, 3275)?.alpha).toBeCloseTo(0.5, 4);
    expect(keysAt(keys, 3400)).toBeNull();
  });

  const corner = { x: 0.8, y: 0.7, width: 0.1, height: 0.2, radius: 0.5 };
  const middle = { x: 0.4, y: 0.4, width: 0.2, height: 0.2, radius: 0.18 };

  test("the camera is where it was, or where the edit puts it", () => {
    const moves = [
      { tMs: 40, place: corner },
      { tMs: 5000, place: middle },
    ];
    expect(cameraAt(moves, null, 0)).toBe(corner);
    expect(cameraAt(moves, null, 4999)).toBe(corner);
    expect(cameraAt(moves, null, 5000)).toBe(middle);
    expect(cameraAt(moves, middle, 0)).toBe(middle);
    expect(cameraAt([], null, 0)).toBeNull();
  });

  test("the camera keeps its shape as it grows, and stays on the picture", () => {
    // Twice as wide as tall: 0.1 by 0.2 is a square there.
    const picture = { width: 2000, height: 1000 };
    expect(cameraShape(corner, picture)).toBe("circle");
    const grown = resizeCamera(corner, picture, { height: 0.5 });
    expect(grown.width).toBeCloseTo(0.25, 5);
    expect(grown.radius).toBe(0.5);
    expect(grown.x + grown.width).toBeLessThanOrEqual(1);
    expect(grown.y + grown.height).toBeLessThanOrEqual(1);
    const wide = resizeCamera(corner, picture, { shape: "wide" });
    expect(cameraShape(wide, picture)).toBe("wide");
    expect(wide.height).toBeCloseTo(0.2, 5);
    const moved = moveCamera(corner, 5, -5);
    expect([moved.x, moved.y]).toEqual([0.9, 0]);
  });

  test("each sound has its volume, and one track has only one", () => {
    const none = { screen: null, camera: null, microphone: null, system: null };
    expect(soundTracks(none)).toEqual(["sound"]);
    expect(
      soundTracks({ ...none, microphone: "/m.m4a", system: "/s.m4a" }),
    ).toEqual(["microphone", "system"]);

    const edit = { ...emptyEdit(1000), muted: true };
    expect(volumeOf(edit, "microphone")).toBe(0);
    const heard = withVolume(edit, "microphone", 0.4);
    expect(volumeOf(heard, "microphone")).toBe(0.4);
    expect(volumeOf(heard, "system")).toBe(0);
  });
});
