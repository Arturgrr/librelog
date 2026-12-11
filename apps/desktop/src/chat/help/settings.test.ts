import { describe, expect, it } from "vitest";

import { describeSettings } from "./settings";

describe("describeSettings", () => {
  it("shares choices and switches but not the user's own words", () => {
    const described = describeSettings({
      current_llm_model: "model-a",
      auto_summary: false,
      profile_about_me: "I manage the Acme account",
      dictation_voice_prompt_phrase: "make it pirate",
      command_palette_shortcut: "Control+Shift+KeyK",
    });

    expect(described).toContain("current_llm_model: model-a");
    expect(described).toContain("auto_summary: false");
    expect(described).toContain("command_palette_shortcut: Control+Shift+KeyK");
    expect(described).not.toContain("Acme");
    expect(described).not.toContain("pirate");
  });
});
