import { describe, expect, it, vi } from "vitest";

vi.mock("~/ai/hooks", () => ({
  useLanguageModel: () => null,
  useLanguageModelFactory: () => () => null,
}));

import type { LlmModelEntry } from "@anlg/plugin-local-llm";

import { pickBuiltinHelpModel } from "./model";

const entry = (
  id: string,
  options: Partial<Pick<LlmModelEntry, "downloaded" | "best" | "default">> & {
    tooLarge?: boolean;
  } = {},
) =>
  ({
    id,
    downloaded: options.downloaded ?? false,
    best: options.best ?? false,
    default: options.default ?? false,
    admission: {
      fit: options.tooLarge ? "tooLarge" : "fits",
      context: options.tooLarge ? null : 8192,
    },
  }) as unknown as LlmModelEntry;

describe("pickBuiltinHelpModel", () => {
  it("prefers a downloaded model that fits, then the recommended one", () => {
    expect(
      pickBuiltinHelpModel([
        entry("big", { downloaded: true, tooLarge: true }),
        entry("best", { best: true }),
        entry("small", { downloaded: true }),
      ])?.id,
    ).toBe("small");
    expect(
      pickBuiltinHelpModel([
        entry("onboarding", { default: true }),
        entry("best", { best: true }),
      ])?.id,
    ).toBe("best");
    expect(pickBuiltinHelpModel([entry("big", { tooLarge: true })])).toBe(null);
  });
});
