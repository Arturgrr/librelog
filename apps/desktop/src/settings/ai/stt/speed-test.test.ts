import { describe, expect, test } from "vitest";

import { suggestFromSpeedTest, transcriptionSpeed } from "./speed-test";

describe("suggestFromSpeedTest", () => {
  const order = ["turbo", "parakeet", "small"];

  test("suggests the best-ranked model that keeps up live", () => {
    expect(
      suggestFromSpeedTest(
        [
          { model: "small", speed: 9 },
          { model: "turbo", speed: 1.2 },
          { model: "parakeet", speed: 4 },
        ],
        order,
      ),
    ).toEqual({ model: "parakeet", live: true });
  });

  test("falls back to the fastest, after recording, when none keeps up", () => {
    expect(
      suggestFromSpeedTest(
        [
          { model: "turbo", speed: 0.4 },
          { model: "small", speed: 1.5 },
        ],
        order,
      ),
    ).toEqual({ model: "small", live: false });
  });

  test("ranks models missing from the order last", () => {
    expect(
      suggestFromSpeedTest(
        [
          { model: "custom", speed: 5 },
          { model: "small", speed: 3 },
        ],
        order,
      ),
    ).toEqual({ model: "small", live: true });
  });

  test("suggests nothing without a result that ran", () => {
    expect(suggestFromSpeedTest([], order)).toBeNull();
    expect(suggestFromSpeedTest([{ model: "small", speed: 0 }], order)).toBe(
      null,
    );
  });
});

test("transcriptionSpeed is audio time per working time", () => {
  expect(transcriptionSpeed(10_000, 2_500)).toBe(4);
  expect(transcriptionSpeed(10_000, 0)).toBe(0);
});
