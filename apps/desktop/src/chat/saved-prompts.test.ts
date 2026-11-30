import { describe, expect, it, vi } from "vitest";

import { expandSlashPrompt } from "./saved-prompts";

vi.mock("~/shared/config", () => ({ useConfigValue: vi.fn() }));

const prompts = [
  { id: "1", name: "tldr", text: "Give me a TL;DR of this meeting." },
];

describe("expandSlashPrompt", () => {
  it("runs a saved prompt by its /name, keeping what follows it", () => {
    expect(expandSlashPrompt("/tldr", prompts)).toBe(
      "Give me a TL;DR of this meeting.",
    );
    expect(expandSlashPrompt("/TLDR in Spanish", prompts)).toBe(
      "Give me a TL;DR of this meeting.\n\nin Spanish",
    );
    expect(expandSlashPrompt("/unknown thing", prompts)).toBe("/unknown thing");
    expect(expandSlashPrompt("use /tldr later", prompts)).toBe(
      "use /tldr later",
    );
  });
});
