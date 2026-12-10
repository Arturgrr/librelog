import { renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  showNotification: vi.fn(async () => ({ status: "ok", data: null })),
  config: {} as Record<string, unknown>,
}));

vi.mock("@anlg/plugin-dictation", () => ({ commands: {} }));
vi.mock("@anlg/plugin-notification", () => ({
  commands: { showNotification: mocks.showNotification },
}));
vi.mock("~/settings/queries", () => ({
  getStoredSettingValues: vi.fn(),
  setSettingValue: vi.fn(),
}));
vi.mock("./presets", () => ({ useActiveDictationPreset: () => null }));
vi.mock("./refine", () => ({ useSpokenLanguageDetected: () => false }));
vi.mock("~/shared/config", () => ({
  useConfigValue: (key: string) => mocks.config[key],
  resolveConfigValue: vi.fn(),
}));

import {
  languageToOffer,
  reportedLanguage,
  useLanguageSuggestion,
} from "./language-suggestion";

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

  it("shows no suggestion while notifications are turned off", async () => {
    mocks.config = {
      dictation_language_suggestions: true,
      dictation_language: "",
      ai_language: "en",
      spoken_languages: ["en"],
      dictation_language_dismissed: [],
      notification_disabled: true,
    };
    const { result } = renderHook(() => useLanguageSuggestion());

    result.current("olá, tudo bem", "pt");
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(mocks.showNotification).not.toHaveBeenCalled();
  });
});
