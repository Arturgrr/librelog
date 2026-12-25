import { describe, expect, test, vi } from "vitest";

import { autoSttSelection } from "./auto-model";

vi.mock("~/settings/ai/stt/speech-engine", () => ({ sttDevicesQuery: {} }));

const PARAKEET = "gguf-parakeet-tdt-0.6b-v3";
const WHISPER = "gguf-whisper-large-v3-turbo";
const GIGAAM = "gguf-gigaam-multilingual-v2";
const models = [
  { id: PARAKEET, languages: ["en", "pt", "ru"], isDownloaded: true },
  { id: WHISPER, languages: ["*"], isDownloaded: true },
  { id: GIGAAM, languages: ["ru", "en"], isDownloaded: true },
];
const pick = (
  overrides: Partial<Parameters<typeof autoSttSelection>[0]> = {},
) =>
  autoSttSelection({
    values: { current_stt_provider: "gguf", current_stt_model: WHISPER },
    models,
    languages: ["pt"],
    dictationLanguage: "",
    dictationPreset: false,
    cpu: false,
    ...overrides,
  });

describe("autoSttSelection", () => {
  test("picks the best downloaded model and settles on it", () => {
    expect(pick()).toEqual({ current_stt_model: PARAKEET });
    expect(
      pick({
        values: { current_stt_provider: "gguf", current_stt_model: PARAKEET },
      }),
    ).toBeNull();
  });

  test("never picks a model that is not downloaded", () => {
    expect(
      pick({
        models: models.map((model) => ({
          ...model,
          isDownloaded: model.id === WHISPER,
        })),
      }),
    ).toBeNull();
  });

  test("gives dictation its own model while it is set to one language", () => {
    const values = {
      current_stt_provider: "gguf",
      current_stt_model: PARAKEET,
    };
    const own = { dictation_stt_provider: "gguf", dictation_stt_model: GIGAAM };
    expect(pick({ values, dictationLanguage: "ru" })).toEqual(own);
    expect(
      pick({ values: { ...values, ...own }, dictationLanguage: "ru" }),
    ).toBeNull();
    expect(pick({ values: { ...values, ...own } })).toEqual({
      dictation_stt_provider: "",
      dictation_stt_model: "",
    });
  });

  test("leaves cloud models and dictation presets alone", () => {
    expect(
      pick({
        values: {
          current_stt_provider: "deepgram",
          current_stt_model: "nova-3-general",
        },
      }),
    ).toBeNull();
    expect(
      pick({
        values: { current_stt_provider: "gguf", current_stt_model: PARAKEET },
        dictationLanguage: "ru",
        dictationPreset: true,
      }),
    ).toBeNull();
  });
});
