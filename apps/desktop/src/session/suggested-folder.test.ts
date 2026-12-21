import { MockLanguageModelV3 } from "ai/test";
import { describe, expect, it } from "vitest";

import { matchFolder, pickFolder } from "./suggested-folder";

function replying(text: string) {
  return new MockLanguageModelV3({
    doGenerate: async () => ({
      content: [{ type: "text" as const, text }],
      finishReason: { unified: "stop" as const, raw: "stop" },
      usage: {
        inputTokens: { total: 4, noCache: 4, cacheRead: 0, cacheWrite: 0 },
        outputTokens: { total: 2, text: 2, reasoning: 0 },
      },
      warnings: [],
    }),
  });
}

const folders = ["Clients/Acme", "Hiring", "Weekly"];

describe("matchFolder", () => {
  it("takes only one of the existing folders, ignoring case and slashes", () => {
    expect(matchFolder("clients/acme/", folders)).toBe("Clients/Acme");
    expect(matchFolder("Marketing", folders)).toBeNull();
    expect(matchFolder(null, folders)).toBeNull();
  });
});

describe("pickFolder", () => {
  it("returns the model's pick when it is a folder", async () => {
    await expect(
      pickFolder({
        model: replying(JSON.stringify({ folder: "Hiring" })),
        title: "Interview with Ana",
        summary: "Candidate for the backend role.",
        folders,
      }),
    ).resolves.toBe("Hiring");
  });

  it("never suggests a folder the model made up", async () => {
    await expect(
      pickFolder({
        model: replying(JSON.stringify({ folder: "Interviews" })),
        title: "Interview with Ana",
        summary: "Candidate for the backend role.",
        folders,
      }),
    ).resolves.toBeNull();
  });
});
