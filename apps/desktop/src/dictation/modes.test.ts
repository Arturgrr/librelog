import { describe, expect, it } from "vitest";

import {
  type DictationMode,
  modelSwitchAtStart,
  parseDictationModes,
  spokenMode,
  withMode,
} from "./modes";
import type { DictationPreset } from "./presets";
import type { RefineOptions } from "./refine";

const english: DictationPreset = {
  id: "en",
  language: "en",
  provider: "gguf",
  model: "whisper-small",
  modelLabel: "Whisper Small",
};
const portuguese: DictationPreset = {
  id: "pt",
  language: "pt",
  provider: "deepgram",
  model: "nova-3",
  modelLabel: "Nova 3",
};
const own = { provider: "soniqo", model: "parakeet", presetId: "" };

function mode(presetId: string | null): DictationMode {
  return {
    id: `mode-${presetId}`,
    name: "",
    apps: ["Code"],
    websites: [],
    cleanup: null,
    instructions: "",
    style: null,
    voicePrompt: null,
    presetId,
    promptId: null,
    codeCommands: null,
  };
}

describe("modelSwitchAtStart", () => {
  it("records with the mode's model and comes back to yours where no mode sets one", () => {
    const toEnglish = modelSwitchAtStart({
      mode: mode("en"),
      presets: [english, portuguese],
      selection: own,
      restore: null,
    });
    expect(toEnglish).toEqual({
      type: "switch",
      to: { provider: "gguf", model: "whisper-small", presetId: "en" },
      restore: {
        to: own,
        applied: { provider: "gguf", model: "whisper-small" },
      },
    });
    if (toEnglish.type !== "switch") throw new Error("expected a switch");

    // From one mode's model to another's, your own is still the one to restore.
    const toPortuguese = modelSwitchAtStart({
      mode: mode("pt"),
      presets: [english, portuguese],
      selection: toEnglish.to,
      restore: toEnglish.restore,
    });
    expect(toPortuguese).toMatchObject({
      type: "switch",
      to: { presetId: "pt" },
      restore: { to: own },
    });
    if (toPortuguese.type !== "switch") throw new Error("expected a switch");

    expect(
      modelSwitchAtStart({
        mode: null,
        presets: [english, portuguese],
        selection: toPortuguese.to,
        restore: toPortuguese.restore,
      }),
    ).toEqual({ type: "switch", to: own, restore: null });
  });

  it("never switches away from a model picked by hand since a mode switched", () => {
    const restore = {
      to: own,
      applied: { provider: "gguf", model: "whisper-small" },
    };
    const picked = { provider: "openai", model: "whisper-1", presetId: "" };
    expect(
      modelSwitchAtStart({
        mode: null,
        presets: [english],
        selection: picked,
        restore,
      }),
    ).toEqual({ type: "keep", restore: null });
    // A mode still switches from it, and then comes back to it.
    expect(
      modelSwitchAtStart({
        mode: mode("en"),
        presets: [english],
        selection: picked,
        restore,
      }),
    ).toMatchObject({ type: "switch", restore: { to: picked } });
    // Already on the mode's model, or a mode without one: nothing to do.
    expect(
      modelSwitchAtStart({
        mode: mode("en"),
        presets: [english],
        selection: { ...english, presetId: "en" },
        restore: null,
      }),
    ).toEqual({ type: "keep", restore: null });
    expect(
      modelSwitchAtStart({
        mode: mode("deleted"),
        presets: [english],
        selection: own,
        restore: null,
      }),
    ).toEqual({ type: "keep", restore: null });
  });
});

describe("withMode", () => {
  it("replaces only what the mode sets", () => {
    const options = {
      cleanup: true,
      voiceEdit: true,
      context: false,
      replacements: [],
      vocabulary: [],
      spoken: {
        languages: ["en"],
        fillers: true,
        formatting: true,
        symbols: true,
      },
      instructions: "Use British spelling.",
      deadlineMs: 6_000,
      voicePrompt: true,
      voicePromptPhrase: "",
      style: "polished",
      neutralVoice: false,
      assistantName: "",
    } satisfies RefineOptions;
    const [chat] = parseDictationModes(
      JSON.stringify([
        {
          id: "chat",
          name: "Chat",
          apps: ["Slack"],
          cleanup: false,
          instructions: "  ",
          style: "casual",
          voicePrompt: "yes",
        },
      ]),
    );
    expect(withMode(options, chat ?? null)).toEqual({
      ...options,
      cleanup: false,
      style: "casual",
    });
    expect(withMode(options, null)).toBe(options);
  });
});

describe("spokenMode", () => {
  const email = { ...mode(null), id: "email", trigger: "e-mail" };
  const notes = { ...mode(null), id: "notes", trigger: "nota rápida" };

  it("uses the mode whose word starts the dictation and drops the word", () => {
    expect(spokenMode("E-mail, hi John.", [notes, email])).toEqual({
      mode: email,
      text: "Hi John.",
    });
    expect(spokenMode("Nota rapida: comprar pão", [email, notes])).toEqual({
      mode: notes,
      text: "Comprar pão",
    });
  });

  it("leaves a dictation that only says the word, or says it later", () => {
    expect(spokenMode("E-mail.", [email])).toBeNull();
    expect(spokenMode("Send the email now", [email])).toBeNull();
    expect(spokenMode("Hi", [{ ...email, trigger: "" }])).toBeNull();
  });
});
