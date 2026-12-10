import { describe, expect, it, vi } from "vitest";

vi.mock("@anlg/plugin-dictation", () => ({ commands: {} }));
vi.mock("@anlg/plugin-notification", () => ({ commands: {} }));
vi.mock("~/settings/queries", () => ({
  getStoredSettingValues: vi.fn(),
  setSettingValue: vi.fn(),
}));

import { languageToOffer, reportedLanguage } from "./language-suggestion";

describe("dictation language suggestion", () => {
  it("offers the language most words were heard in unless it was chosen or turned down", () => {
    const heard = reportedLanguage([
      { metadata: { language: "pt" } },
      { metadata: { language: "en" } },
      { metadata: { language: "pt" } },
      { metadata: null },
    ]);
    expect(heard).toBe("pt");
    expect(languageToOffer({ chosen: "en", heard, dismissed: [] })).toBe("pt");
    expect(languageToOffer({ chosen: "pt-BR", heard, dismissed: [] })).toBe(
      null,
    );
    expect(languageToOffer({ chosen: "en", heard, dismissed: ["pt-BR"] })).toBe(
      null,
    );
    expect(languageToOffer({ chosen: "en", heard: null, dismissed: [] })).toBe(
      null,
    );
  });
});
