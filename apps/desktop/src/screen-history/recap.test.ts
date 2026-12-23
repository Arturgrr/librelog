import { expect, it, vi } from "vitest";

vi.mock("@anlg/plugin-screen-history", () => ({ commands: {} }));
vi.mock("~/screen-history/system", () => ({ unwrap: vi.fn() }));

import { recapInput } from "./recap";

it("a busy day fits the model and still reaches its end", () => {
  const start = new Date(2026, 11, 23, 8).getTime();
  const moments = Array.from({ length: 4_000 }, (_, index) => ({
    id: index,
    startedAt: start + index * 10_000,
    endedAt: start + index * 10_000,
    app: "Editor",
    title: `File ${index}`,
    site: "",
    text: `Same menu\n${`line of ${index} `.repeat(200)}`,
    hasPicture: true,
  }));

  const input = recapInput(moments);

  expect(input.length).toBeLessThanOrEqual(60_000);
  expect(input).toContain("[08:00] Editor · File 0");
  expect(input).toContain("[19:0");
  expect(input.match(/Same menu/g)).toHaveLength(1);
});
