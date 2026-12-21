import { describe, expect, it } from "vitest";

import { resolveLiveLanguages } from "./live-language";

describe("resolveLiveLanguages", () => {
  it("keeps Settings until a language is picked", () => {
    expect(resolveLiveLanguages(["pt", "en"], null)).toEqual({
      languages: ["pt", "en"],
      channel_languages: null,
    });
    expect(
      resolveLiveLanguages(["pt", "en"], { mine: "", theirs: "" }),
    ).toEqual({ languages: ["pt", "en"], channel_languages: null });
  });

  it("switches the whole meeting to one language", () => {
    expect(resolveLiveLanguages(["pt"], { mine: "es", theirs: "" })).toEqual({
      languages: ["es"],
      channel_languages: null,
    });
  });

  it("gives each side of the call its own language", () => {
    expect(resolveLiveLanguages(["pt"], { mine: "pt", theirs: "en" })).toEqual({
      languages: ["pt", "en"],
      channel_languages: { mic: ["pt"], remote: ["en"] },
    });
    expect(
      resolveLiveLanguages(["pt", "es"], { mine: "", theirs: "en" }),
    ).toEqual({
      languages: ["pt", "es", "en"],
      channel_languages: { mic: ["pt", "es"], remote: ["en"] },
    });
  });
});
