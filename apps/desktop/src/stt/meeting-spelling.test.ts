import { beforeEach, describe, expect, it, vi } from "vitest";

const spellMeetingText = vi.hoisted(() => vi.fn());

vi.mock("@anlg/plugin-transcription", () => ({
  commands: { spellMeetingText },
}));

import { meetingSpelling, spellSummary } from "./meeting-spelling";

describe("meeting spelling", () => {
  beforeEach(() => {
    spellMeetingText.mockReset();
    spellMeetingText.mockImplementation(async (texts: string[]) => ({
      status: "ok",
      data: texts.map((text) => text.replace(/posthog/g, "PostHog")),
    }));
  });

  it("spells meetings with the Dictionary only when asked to", () => {
    const values = {
      personalization_dictionary_terms: ["PostHog"],
      personalization_dictionary_fuzzy: "medium",
    };

    expect(meetingSpelling(values)).toBeNull();
    expect(
      meetingSpelling({ ...values, personalization_dictionary_meetings: true }),
    ).toEqual({
      vocabulary: [{ term: "PostHog", soundsLike: [] }],
      fuzzy: "medium",
    });
  });

  it("spells summary text but leaves code as written", async () => {
    const spelled = await spellSummary(
      {
        type: "doc",
        content: [
          {
            type: "paragraph",
            content: [
              { type: "text", text: "We use posthog " },
              { type: "text", text: "posthog", marks: [{ type: "code" }] },
            ],
          },
          {
            type: "codeBlock",
            content: [{ type: "text", text: "posthog.init()" }],
          },
        ],
      },
      { vocabulary: [{ term: "PostHog", soundsLike: [] }], fuzzy: "off" },
    );

    expect(spelled.content?.[0]?.content?.map((node) => node.text)).toEqual([
      "We use PostHog ",
      "posthog",
    ]);
    expect(spelled.content?.[1]?.content?.[0]?.text).toBe("posthog.init()");
  });
});
